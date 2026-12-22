//! Hands-free's wake word: the small local model that hears "Hey Happy Bot"
//! and the listener that runs it, ported from the reference `wake_word.py`.
//!
//! `install` puts Vosk (`PACKAGE`) into its private environment (`packages`)
//! and unpacks its small English model (`MODEL_URL`, size and SHA-256 pinned)
//! into `features/wake`, part of the relocatable `speech` store; archive
//! entries that would land outside the model folder are refused. Nothing is
//! downloaded while Local Only is on.
//!
//! `WakeListener` pipes `pw-record` (else `parecord`) into `wake_worker.py`
//! run by Vosk's Python, which prints `wake` for each time it hears the phrase;
//! nothing else is recognized, sent or kept. `on_wake` is called on the
//! listener's own thread unless `paused` says a conversation or a reading is
//! going on, and not again within `REARM_SECONDS`. If the programs stop, they
//! are started again after `RESTART_SECONDS`. `stop` ends both process groups
//! and joins the thread.
use super::packages;
use crate::session::{
    api::{Fault, Result},
    store,
};
use nix::{
    sys::signal::{Signal, killpg},
    unistd::Pid,
};
use std::{
    io::{BufRead, BufReader},
    os::unix::process::CommandExt,
    path::PathBuf,
    process::{Child, Command, Stdio},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    thread::JoinHandle,
    time::{Duration, Instant},
};

pub(super) const PACKAGE: &str = "vosk==0.3.45";
const MODEL_NAME: &str = "vosk-model-small-en-us-0.15";
const MODEL_SIZE: u64 = 41205931;
const MODEL_SHA256: &str = "30f26242c4eb449f948e42cb302dd7a686cb29a3423a8367f99ff41780942498";
const PHRASE: &str = "hey happy bot";
const REARM_SECONDS: f64 = 3.0;
const RESTART_SECONDS: u64 = 5;
const WORKER: &str = include_str!("wake_worker.py");

fn model_folder() -> PathBuf {
    packages::folder().join("wake").join(MODEL_NAME)
}
fn model_ready() -> bool {
    model_folder().join("am/final.mdl").is_file()
}
pub(super) fn ready() -> bool {
    model_ready() && packages::ready(PACKAGE)
}
fn unexpected() -> Fault {
    Fault::failed("The wake word model was not what was expected.")
}
/// Install Vosk and its model (48 MB in all); nothing when already there.
pub(super) fn install(progress: &dyn Fn(&str), local_only: bool) -> Result<()> {
    progress("Installing the wake word listener");
    packages::install(PACKAGE, local_only)?;
    if model_ready() {
        return Ok(());
    }
    progress("Downloading the wake word model (41 MB)");
    let parent = packages::folder().join("wake");
    let archive = parent.join(format!("{MODEL_NAME}.zip"));
    packages::download(
        &format!("https://alphacephei.com/vosk/models/{MODEL_NAME}.zip"),
        &archive,
        MODEL_SIZE,
        MODEL_SHA256,
        local_only,
    )?;
    let result = unpack(&archive, &parent);
    let _ = std::fs::remove_file(&archive);
    result
}
/// Unpack `archive` into `parent` when every entry stays in the model folder.
fn unpack(archive: &std::path::Path, parent: &std::path::Path) -> Result<()> {
    let file = std::fs::File::open(archive).map_err(|_| store::storage())?;
    let mut bundle = zip::ZipArchive::new(file).map_err(|_| unexpected())?;
    for name in bundle.file_names() {
        let path = std::path::Path::new(name);
        if name.starts_with('/')
            || path
                .components()
                .any(|c| c == std::path::Component::ParentDir)
            || !name.starts_with(&format!("{MODEL_NAME}/"))
        {
            return Err(unexpected());
        }
    }
    bundle.extract(parent).map_err(|_| unexpected())
}
fn recorder() -> Result<Command> {
    let (program, args): (_, &[&str]) =
        if let Some(p) = crate::session::platform::files::program("pw-record") {
            (
                p,
                &["--rate", "16000", "--channels", "1", "--format", "s16", "-"],
            )
        } else if let Some(p) = crate::session::platform::files::program("parecord") {
            (
                p,
                &["--rate=16000", "--channels=1", "--format=s16le", "--raw"],
            )
        } else {
            return Err(Fault::failed(
                "Hands-free needs PipeWire's pw-record (or parecord) to hear the microphone.",
            ));
        };
    let mut cmd = Command::new(program);
    cmd.args(args).process_group(0);
    Ok(cmd)
}

type Callback = Box<dyn Fn() + Send + Sync>;
type Paused = Box<dyn Fn() -> bool + Send + Sync>;
struct Shared {
    on_wake: Callback,
    paused: Paused,
    stopping: AtomicBool,
    children: Mutex<Vec<Child>>,
    last_wake: Mutex<Option<Instant>>,
}
pub(super) struct WakeListener {
    shared: Arc<Shared>,
    thread: Option<JoinHandle<()>>,
}
fn end(children: &mut Vec<Child>) {
    for child in children.iter() {
        let _ = killpg(Pid::from_raw(child.id() as i32), Signal::SIGTERM);
    }
    for child in children.iter_mut() {
        let grace = Instant::now() + Duration::from_secs(3);
        while child.try_wait().ok().flatten().is_none() && Instant::now() < grace {
            std::thread::sleep(Duration::from_millis(20));
        }
        let _ = killpg(Pid::from_raw(child.id() as i32), Signal::SIGKILL);
        let _ = child.wait();
    }
    children.clear();
}
impl Shared {
    /// One line from the worker; true when it starts a conversation.
    fn heard(&self, line: &str) -> bool {
        if line.trim() != "wake" || (self.paused)() {
            return false;
        }
        let mut last = self.last_wake.lock().unwrap();
        if last.is_some_and(|t| t.elapsed().as_secs_f64() < REARM_SECONDS) {
            return false;
        }
        *last = Some(Instant::now());
        drop(last);
        (self.on_wake)();
        true
    }
    fn run_once(&self) -> Result<()> {
        let mut recording = recorder()?
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|_| Fault::failed("The microphone could not be opened."))?;
        let audio = recording.stdout.take().unwrap();
        let spawned = Command::new(packages::python(PACKAGE))
            .args(["-I", "-c", WORKER])
            .arg(model_folder())
            .arg(PHRASE)
            .process_group(0)
            .stdin(audio)
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn();
        let mut worker = match spawned {
            Ok(w) => w,
            Err(_) => {
                end(&mut vec![recording]);
                return Err(Fault::failed("The wake word listener could not run."));
            }
        };
        let lines = worker.stdout.take().unwrap();
        self.children.lock().unwrap().extend([recording, worker]);
        if self.stopping.load(Ordering::SeqCst) {
            end(&mut self.children.lock().unwrap());
            return Ok(());
        }
        for line in BufReader::new(lines).lines() {
            let Ok(line) = line else { break };
            if self.stopping.load(Ordering::SeqCst) {
                break;
            }
            self.heard(&line);
        }
        end(&mut self.children.lock().unwrap());
        Ok(())
    }
}
impl WakeListener {
    pub fn start(on_wake: Callback, paused: Paused) -> Result<Self> {
        if !ready() {
            return Err(Fault::failed(
                "The wake word listener is not installed yet.",
            ));
        }
        let shared = Arc::new(Shared {
            on_wake,
            paused,
            stopping: AtomicBool::new(false),
            children: Mutex::default(),
            last_wake: Mutex::default(),
        });
        let worker = shared.clone();
        let thread = std::thread::Builder::new()
            .name("wake-word".into())
            .spawn(move || {
                while !worker.stopping.load(Ordering::SeqCst) {
                    if let Err(e) = worker.run_once() {
                        eprintln!("The wake word listener could not run: {}", e.message);
                    }
                    for _ in 0..RESTART_SECONDS * 10 {
                        if worker.stopping.load(Ordering::SeqCst) {
                            return;
                        }
                        std::thread::sleep(Duration::from_millis(100));
                    }
                }
            })
            .map_err(|_| Fault::failed("The wake word listener could not run."))?;
        Ok(Self {
            shared,
            thread: Some(thread),
        })
    }
    pub fn stop(mut self) {
        self.shared.stopping.store(true, Ordering::SeqCst);
        end(&mut self.shared.children.lock().unwrap());
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{io::Write, sync::atomic::AtomicUsize};
    #[test]
    fn wakes_are_ignored_while_busy_and_just_after_one() {
        let count = Arc::new(AtomicUsize::new(0));
        let busy = Arc::new(AtomicBool::new(false));
        let (c, b) = (count.clone(), busy.clone());
        let shared = Shared {
            on_wake: Box::new(move || {
                c.fetch_add(1, Ordering::SeqCst);
            }),
            paused: Box::new(move || b.load(Ordering::SeqCst)),
            stopping: AtomicBool::new(false),
            children: Mutex::default(),
            last_wake: Mutex::default(),
        };
        assert!(!shared.heard("something else"));
        assert!(shared.heard("wake\n"));
        assert!(!shared.heard("wake"), "re-armed too soon");
        *shared.last_wake.lock().unwrap() = Some(Instant::now() - Duration::from_secs(4));
        busy.store(true, Ordering::SeqCst);
        assert!(!shared.heard("wake"));
        busy.store(false, Ordering::SeqCst);
        assert!(shared.heard("wake"));
        assert_eq!(count.load(Ordering::SeqCst), 2);
    }
    #[test]
    fn a_model_archive_reaching_outside_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        for (name, ok) in [
            (format!("{MODEL_NAME}/am/final.mdl"), true),
            (format!("{MODEL_NAME}/../evil"), false),
            ("other/x".to_owned(), false),
        ] {
            let archive = dir.path().join("m.zip");
            let mut zip = zip::ZipWriter::new(std::fs::File::create(&archive).unwrap());
            zip.start_file(name.as_str(), zip::write::SimpleFileOptions::default())
                .unwrap();
            zip.write_all(b"model").unwrap();
            zip.finish().unwrap();
            let out = dir.path().join("out");
            assert_eq!(unpack(&archive, &out).is_ok(), ok, "{name}");
        }
        assert!(
            dir.path()
                .join(format!("out/{MODEL_NAME}/am/final.mdl"))
                .is_file()
        );
        assert!(!dir.path().join("evil").exists());
    }
}
