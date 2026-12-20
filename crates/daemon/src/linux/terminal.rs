//! Shared terminal lifecycle for assistant commands and office installs.
use super::{
    api::{Fault, Result},
    platform, store,
};
use std::{
    fs::File,
    io::{self, Read, Seek, SeekFrom},
    path::Path,
    process::Stdio,
    time::{Duration, Instant},
};
use tokio::task::JoinHandle;

pub(super) const FLATPAK: &[(&str, &str)] =
    &[("kwi", "org.kde.kwi"), ("konsole", "org.kde.konsole")];
const WAIT: Duration = Duration::from_secs(4 * 3600);

/// Report a missing dependency before prompting or starting a job. Without
/// the recorder the shell can only return status 127 and an empty transcript.
pub(super) fn check_helpers() -> Result<()> {
    for (binary, description) in [
        ("bash", "Bash"),
        ("script", "the util-linux script program"),
    ] {
        if platform::files::program(binary).is_none() {
            return Err(Fault::new(
                "unavailable",
                format!(
                    "Happy Bot needs {description} to run commands in a terminal. No command ran."
                ),
            ));
        }
    }
    Ok(())
}

pub(super) fn name_of(path: &Path) -> String {
    let base = path
        .file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned();
    FLATPAK
        .iter()
        .find(|(_, app)| *app == base)
        .map_or(base, |(n, _)| (*n).to_owned())
}
/// The reference's `shlex.quote`.
pub(super) fn quote(word: &str) -> String {
    let safe = !word.is_empty()
        && word
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "@%+=:,./-_".contains(c));
    if safe {
        word.to_owned()
    } else {
        format!("'{}'", word.replace('\'', "'\"'\"'"))
    }
}
/// The argument list opening `terminal` running `command`, recorded to `log`, status to `status`.
fn argv(
    terminal: &Path,
    command: &str,
    directory: &Path,
    log: &Path,
    status: &Path,
) -> Vec<String> {
    let run = format!(
        "SHELL=\"$BASH\" script --quiet --flush --return --log-out {} --command {}; status=$?; echo $status > {}",
        quote(&log.to_string_lossy()),
        quote(command),
        quote(&status.to_string_lossy())
    );
    let script = format!(
        "cd {} || exit 1; {run}\necho; echo \"Finished with exit status $status.\"; read -r -n 1 -s -p 'Press any key to close this window.'; exit $status",
        quote(&directory.to_string_lossy())
    );
    let t = terminal.to_string_lossy().into_owned();
    let tail = ["bash".to_owned(), "-c".into(), script];
    let head: Vec<String> = match name_of(terminal).as_str() {
        "konsole" => vec![t, "--separate".into(), "-e".into()],
        "gnome-terminal" | "kgx" => vec![t, "--".into()],
        "kitty" | "foot" => vec![t],
        "wezterm" => vec![t, "start".into(), "--".into()],
        _ => vec![t, "-e".into()],
    };
    head.into_iter().chain(tail).collect()
}

/// Keep the terminal alive when an assistant turn stops waiting. The
/// detached waiter reaps it even if no other terminal is ever opened.
pub(super) struct Window {
    files: tempfile::TempDir,
    closed: JoinHandle<()>,
    started: Instant,
}

pub(super) enum Outcome {
    Finished(u8),
    Closed,
    Timeout,
}

impl std::fmt::Display for Outcome {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Finished(code) => write!(f, "finished with exit status {code}"),
            Self::Closed => {
                f.write_str("the terminal window was closed before the command finished")
            }
            Self::Timeout => {
                f.write_str("stopped waiting after the time limit. The terminal is still open")
            }
        }
    }
}

impl Window {
    pub fn open(terminal: &Path, command: &str, directory: &Path) -> Result<Self> {
        check_helpers()?;
        let work = platform::runtime_root();
        store::mkdir(&work).map_err(|_| store::storage())?;
        // Removing the directory also prevents a late exit from recreating a
        // status file after cancellation or timeout.
        let files = tempfile::Builder::new()
            .prefix("terminal-")
            .tempdir_in(work)
            .map_err(|_| store::storage())?;
        let args = argv(
            terminal,
            command,
            directory,
            &files.path().join("output"),
            &files.path().join("status"),
        );
        let mut child = tokio::process::Command::new(terminal)
            .args(&args[1..])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .process_group(0)
            .spawn()
            .map_err(|e| Fault::failed(format!("could not open a terminal: {e}")))?;
        let closed = tokio::spawn(async move {
            let _ = child.wait().await;
        });
        Ok(Self {
            files,
            closed,
            started: Instant::now(),
        })
    }

    pub fn outcome(&self) -> Option<Outcome> {
        // Check the child first. It can write status and exit between polls.
        let closed = self.closed.is_finished();
        let code = File::open(self.files.path().join("status"))
            .ok()
            .and_then(|file| io::read_to_string(file.take(8)).ok())
            .and_then(|s| s.strip_suffix('\n')?.parse::<u8>().ok());
        if let Some(code) = code {
            Some(Outcome::Finished(code))
        } else if closed {
            Some(Outcome::Closed)
        } else if self.started.elapsed() > WAIT {
            Some(Outcome::Timeout)
        } else {
            None
        }
    }

    pub fn recent(&self) -> String {
        sample(&self.files.path().join("output"), 0, 16 * 1024).unwrap_or_default()
    }

    pub fn transcript(&self) -> String {
        sample(&self.files.path().join("output"), 32 * 1024, 64 * 1024).unwrap_or_default()
    }
}

/// Large logs can grow while being read. Seek to the latest bytes and bound
/// both reads, including when the file grows past the original length.
fn sample(path: &Path, head: u64, tail: u64) -> io::Result<String> {
    let mut file = File::open(path)?;
    let len = file.metadata()?.len();
    let mut bytes = Vec::new();
    let remaining = if len > head + tail {
        if head != 0 {
            file.by_ref().take(head).read_to_end(&mut bytes)?;
            bytes.extend_from_slice(b"\n[...]\n");
        }
        file.seek(SeekFrom::Start(len - tail))?;
        tail
    } else {
        len
    };
    file.take(remaining).read_to_end(&mut bytes)?;
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn terminal_lines_keep_the_window_open_and_record_status() {
        let line = argv(
            Path::new("/usr/bin/konsole"),
            "ls -l",
            Path::new("/home/u"),
            Path::new("/r/t.log"),
            Path::new("/r/t.status"),
        );
        assert_eq!(
            &line[..5],
            ["/usr/bin/konsole", "--separate", "-e", "bash", "-c"]
        );
        assert!(line[5].contains("--command 'ls -l'") && line[5].contains("> /r/t.status"));
        assert_eq!(
            argv(
                Path::new("/x/org.kde.kwi"),
                "x",
                Path::new("/"),
                Path::new("/l"),
                Path::new("/s")
            )[1],
            "-e"
        );
        assert_eq!(quote("it's"), "'it'\"'\"'s'");
    }

    #[test]
    fn office_terminal_arguments_follow_the_reference() {
        let line = argv(
            Path::new("/usr/bin/konsole"),
            "flatpak install x",
            Path::new("/home/me with spaces"),
            Path::new("/r/l"),
            Path::new("/r/s"),
        );
        assert_eq!(
            &line[..5],
            ["/usr/bin/konsole", "--separate", "-e", "bash", "-c"]
        );
        assert!(line[5].starts_with("cd '/home/me with spaces' || exit 1; SHELL=\"$BASH\" script --quiet --flush --return --log-out /r/l --command 'flatpak install x'; status=$?; echo $status > /r/s"));
        let foot = argv(
            Path::new("/bin/foot"),
            "x",
            Path::new("/"),
            Path::new("l"),
            Path::new("s"),
        );
        assert_eq!(foot[1], "bash");
    }

    #[test]
    fn output_reads_only_the_requested_ranges() {
        use std::io::Write;
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("output");
        let mut file = File::create(&path).unwrap();
        assert_eq!(sample(&path, 0, 4).unwrap(), "");
        file.write_all(b"headtail").unwrap();
        assert_eq!(sample(&path, 4, 4).unwrap(), "headtail");
        assert_eq!(sample(&path, 0, 4).unwrap(), "tail");
        file.seek(SeekFrom::Start(256 * 1024 * 1024)).unwrap();
        file.write_all("final ✓".as_bytes()).unwrap();
        assert_eq!(sample(&path, 4, 9).unwrap(), "head\n[...]\nfinal ✓");
        assert_eq!(sample(&path, 0, 9).unwrap(), "final ✓");
    }

    #[tokio::test]
    async fn status_is_complete_before_a_window_can_report_success() {
        let files = tempfile::tempdir().unwrap();
        let path = files.path().join("status");
        let (finish, wait) = tokio::sync::oneshot::channel();
        let mut window = Window {
            files,
            closed: tokio::spawn(async {
                let _ = wait.await;
            }),
            started: Instant::now(),
        };
        std::fs::write(&path, "0").unwrap();
        assert!(window.outcome().is_none());
        std::fs::write(&path, "17\n").unwrap();
        finish.send(()).unwrap();
        (&mut window.closed).await.unwrap();
        assert!(matches!(window.outcome(), Some(Outcome::Finished(17))));
        std::fs::remove_file(&path).unwrap();
        assert!(matches!(window.outcome(), Some(Outcome::Closed)));
        drop(window);
        assert!(std::fs::write(&path, "0\n").is_err());
    }
}
