//! Read aloud: one reply or voice sample at a time, with stop, ported from
//! the reference `read_aloud.Reader`.
//!
//! `Reader::start` rewrites a reply with `spoken::speakable` and speaks it
//! with Piper (`piper --model M [--speaker N] --output_file reply.wav`, then
//! the audio player) or Speech Dispatcher (`dispatcher::speak`), according to
//! `voice.speech_engine`. `start_sample` downloads a catalog voice's official
//! sample (at most `piper::MAX_SAMPLE_BYTES`) and plays it. `piper_sound` only makes
//! the sound of a text, for a phone that plays it (`remote`). Each job gets a
//! random id; `status` reports `{"playing"}` plus `error` once it ended, only
//! for the current id, and `stop` ends only the current (or the given) job.
//!
//! Work runs on its own thread. Programs run without a shell in their own
//! process group; `wait` polls them and the stop flag every 100 ms and sends
//! SIGTERM to the group, then SIGKILL after a second, when stopped or late.
//! Synthesized audio lives in a private temporary directory under the
//! session runtime folder and is removed when the job ends.
use super::{dispatcher, packages, piper, spoken};
use crate::session::{
    api::{Fault, Result},
    platform, store,
};
use happy_bot_core::schema::Voice;
use nix::{
    sys::signal::{Signal, killpg},
    unistd::Pid,
};
use serde_json::{Value, json};
use std::{
    fs,
    os::unix::process::CommandExt,
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

/// Wait for `child`, ending its process group when `stop` is set or after
/// `limit`. `Ok(true)` when it exited successfully, `Ok(false)` on failure,
/// `Err` when it was stopped or late.
pub(super) fn wait(child: &mut Child, stop: &AtomicBool, limit: Duration) -> Result<bool> {
    let deadline = Instant::now() + limit;
    loop {
        if let Some(status) = child.try_wait().map_err(|_| store::storage())? {
            return Ok(status.success());
        }
        if stop.load(Ordering::SeqCst) || Instant::now() >= deadline {
            let group = Pid::from_raw(child.id() as i32);
            let _ = killpg(group, Signal::SIGTERM);
            let grace = Instant::now() + Duration::from_secs(1);
            while child.try_wait().ok().flatten().is_none() && Instant::now() < grace {
                std::thread::sleep(Duration::from_millis(20));
            }
            let _ = killpg(group, Signal::SIGKILL);
            let _ = child.wait();
            return Err(Fault::new("stopped", "Stopped."));
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}
/// Run one program with `stdin`; stopping it is not an error.
fn command(
    program: &Path,
    args: &[&str],
    stop: &AtomicBool,
    stdin: Option<fs::File>,
) -> Result<()> {
    let name = program
        .file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned();
    let mut child = Command::new(program)
        .args(args)
        .process_group(0)
        .stdin(stdin.map_or_else(Stdio::null, Stdio::from))
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| {
            Fault::failed(format!(
                "{name} failed. Check the voice and audio settings."
            ))
        })?;
    match wait(&mut child, stop, Duration::from_secs(24 * 3600)) {
        Ok(true) | Err(_) => Ok(()),
        Ok(false) => Err(Fault::failed(format!(
            "{name} failed. Check the voice and audio settings."
        ))),
    }
}
fn private_folder() -> Result<tempfile::TempDir> {
    let runtime = platform::runtime_root();
    store::mkdir(&runtime).map_err(|_| store::storage())?;
    tempfile::tempdir_in(runtime).map_err(|_| store::storage())
}
/// `--speaker N` for a voice pack whose configuration lists several speakers.
fn speaker_option(model: &Path, speaker: i64) -> Vec<String> {
    let config = PathBuf::from(format!("{}.json", model.display()));
    let speakers = store::bytes(&config, 1024 * 1024)
        .ok()
        .flatten()
        .and_then(|b| serde_json::from_slice::<Value>(&b).ok())
        .and_then(|v| v["num_speakers"].as_i64())
        .filter(|n| *n > 0)
        .unwrap_or(1);
    if speakers > 1 && (0..speakers).contains(&speaker) {
        vec!["--speaker".into(), speaker.to_string()]
    } else {
        vec![]
    }
}
/// The chosen Piper voice, when its files are there.
pub(super) fn piper_voice(voice: &Voice) -> Result<PathBuf> {
    let model = PathBuf::from(&voice.piper_model);
    let model = match model.strip_prefix("~") {
        Ok(rest) => platform::home().join(rest),
        Err(_) => model,
    };
    if model.extension().is_none_or(|e| e != "onnx")
        || !model.is_file()
        || !PathBuf::from(format!("{}.json", model.display())).is_file()
    {
        return Err(Fault::new(
            "not_set_up",
            "No Piper voice is chosen yet. Choose Set up a voice for me.",
        ));
    }
    Ok(model)
}
/// The installed Piper program.
pub(super) fn piper_engine() -> Result<PathBuf> {
    packages::executable(piper::PACKAGE, "piper", false, true)?.ok_or_else(|| {
        Fault::new(
            "not_set_up",
            "Piper is not set up. Choose Set up a voice for me.",
        )
    })
}
/// Writes `text` as sound to `reply.wav` in `directory`.
fn synthesize(text: &str, voice: &Voice, directory: &Path, stop: &AtomicBool) -> Result<PathBuf> {
    let model = piper_voice(voice)?;
    let engine = piper_engine()?;
    let audio = directory.join("reply.wav");
    let source = directory.join("reply.txt");
    fs::write(&source, text).map_err(|_| store::storage())?;
    let input = fs::File::open(&source).map_err(|_| store::storage())?;
    let mut args: Vec<String> = vec!["--model".into(), model.to_string_lossy().into_owned()];
    args.extend(speaker_option(&model, voice.piper_speaker));
    args.extend(["--output_file".into(), audio.to_string_lossy().into_owned()]);
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    command(&engine, &args, stop, Some(input))?;
    Ok(audio)
}
fn piper_speak(text: &str, voice: &Voice, stop: &AtomicBool) -> Result<()> {
    piper_voice(voice)?;
    let player = piper::audio_player()
        .ok_or_else(|| Fault::failed("Piper is not set up. Choose Set up a voice for me."))?;
    let directory = private_folder()?;
    let audio = synthesize(text, voice, directory.path(), stop)?;
    if !stop.load(Ordering::SeqCst) {
        command(&player, &[&audio.to_string_lossy()], stop, None)?;
    }
    Ok(())
}
/// `text` as the bytes of a WAV file, for a phone.
pub(super) fn piper_sound(text: &str, voice: &Voice, stop: &AtomicBool) -> Result<Vec<u8>> {
    let directory = private_folder()?;
    let audio = synthesize(text, voice, directory.path(), stop)?;
    fs::read(audio).map_err(|_| Fault::failed("The voice did not produce any sound."))
}
fn play_sample(url: &str, stop: &AtomicBool) -> Result<()> {
    let player = piper::audio_player().ok_or_else(|| {
        Fault::failed("Install PipeWire, PulseAudio or ALSA's audio tools to hear voices.")
    })?;
    let directory = private_folder()?;
    let sample = directory.path().join("sample.mp3");
    let mut file = fs::File::create(&sample).map_err(|_| store::storage())?;
    piper::fetch(url, 30, piper::MAX_SAMPLE_BYTES, &mut file).map_err(|e| {
        if e.code == "failed" {
            Fault::failed("The voice sample was larger than expected.")
        } else {
            e
        }
    })?;
    drop(file);
    if !stop.load(Ordering::SeqCst) {
        command(&player, &[&sample.to_string_lossy()], stop, None)?;
    }
    Ok(())
}

struct Current {
    job: String,
    stop: Arc<AtomicBool>,
    result: Value,
}
pub(super) struct Reader(Mutex<Current>);
impl Default for Reader {
    fn default() -> Self {
        Self(Mutex::new(Current {
            job: String::new(),
            stop: Default::default(),
            result: json!({"playing":false}),
        }))
    }
}
impl Reader {
    pub fn playing(&self) -> bool {
        self.0.lock().unwrap().result["playing"] == true
    }
    pub fn start(self: &Arc<Self>, text: &Value, voice: &Voice) -> Result<String> {
        let text = text
            .as_str()
            .filter(|t| !t.trim().is_empty())
            .ok_or_else(|| Fault::invalid("Choose a reply to read."))?;
        let spoken = spoken::speakable(text);
        let spoken = if spoken.is_empty() {
            text.trim().to_owned()
        } else {
            spoken
        };
        let voice = voice.clone();
        self.begin(move |stop| {
            if voice.speech_engine == "piper" {
                piper_speak(&spoken, &voice, stop)
            } else {
                dispatcher::speak(&spoken, &voice.dispatcher_voice, stop)
            }
        })
    }
    /// Play a catalog voice's official sample; the voice and speaker are
    /// checked against the catalog before the job starts.
    pub fn start_sample(self: &Arc<Self>, name: &Value, speaker: &Value) -> Result<String> {
        let catalog = piper::catalog()?;
        let url = piper::sample_url(&catalog, name, speaker)?;
        self.begin(move |stop| play_sample(&url, stop))
    }
    fn begin(
        self: &Arc<Self>,
        work: impl FnOnce(&AtomicBool) -> Result<()> + Send + 'static,
    ) -> Result<String> {
        let mut current = self.0.lock().unwrap();
        if current.result["playing"] == true {
            return Err(Fault::invalid(
                "Stop the current reading before starting another.",
            ));
        }
        let job = store::random_id()?;
        let stop = Arc::new(AtomicBool::new(false));
        *current = Current {
            job: job.clone(),
            stop: stop.clone(),
            result: json!({"playing":true}),
        };
        let reader = self.clone();
        std::thread::spawn(move || {
            let mut result = json!({"playing":false});
            if let Err(e) = work(&stop) {
                result["error"] = if e.message.is_empty() {
                    "Could not read aloud.".into()
                } else {
                    e.message.into()
                };
            }
            let mut current = reader.0.lock().unwrap();
            if Arc::ptr_eq(&current.stop, &stop) {
                current.result = result;
            }
        });
        Ok(job)
    }
    pub fn status(&self, job: &str) -> Value {
        let current = self.0.lock().unwrap();
        if job == current.job {
            current.result.clone()
        } else {
            json!({"playing":false})
        }
    }
    /// Stop the given job, or whatever is playing when `job` is `None`.
    pub fn stop(&self, job: Option<&str>) {
        let current = self.0.lock().unwrap();
        if job.is_none_or(|j| j == current.job) {
            current.stop.store(true, Ordering::SeqCst);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn missing_voice_can_retry_and_empty_text_is_refused() {
        let reader = Arc::new(Reader::default());
        let voice = Voice {
            speech_engine: "piper".into(),
            ..Default::default()
        };
        for _ in 0..2 {
            let job = reader.start(&json!("Hello"), &voice).unwrap();
            let deadline = Instant::now() + Duration::from_secs(5);
            while reader.status(&job)["playing"] == true {
                assert!(Instant::now() < deadline);
                std::thread::sleep(Duration::from_millis(10));
            }
            let error = reader.status(&job)["error"].as_str().unwrap().to_owned();
            assert!(error.contains("Set up a voice for me"), "{error}");
        }
        assert!(reader.start(&json!("   "), &voice).is_err());
        assert_eq!(reader.status("other"), json!({"playing":false}));
    }
    #[test]
    fn a_stopped_program_ends_its_group() {
        let stop = AtomicBool::new(true);
        let started = Instant::now();
        command(Path::new("/bin/sh"), &["-c", "sleep 30"], &stop, None).unwrap();
        assert!(started.elapsed() < Duration::from_secs(5));
    }
}
