//! `run_in_terminal`: open a terminal window running a command the user watches, and wait for it.
//!
//! Port of the terminal half of Happy Bot KDE `tools/shell.py`. The terminal
//! is the one chosen in Behaviour (`agent.terminal`), else KDE's default
//! (`TerminalService` or `TerminalApplication` in kdeglobals) when supported,
//! else the first supported one installed, natively or as a Flatpak. Inside the
//! window the command runs under `script` (a real terminal, so password
//! prompts work) recorded to a log in the runtime folder, and its exit status
//! is written to a status file; the window stays open until a key is pressed.
//! The command runs in `sandbox::shell` unless it becomes root
//! (`shell_risk::raises_privileges`): such a command was approved as `danger`
//! and runs as typed where the user types the password.
//!
//! While waiting, `tool_progress` reports the latest output line. Waiting ends
//! when the status appears, the window closes early, four hours pass, or the
//! turn is cancelled; cancelling never kills the window, because stopping an
//! install half-way can break the system. The log and status files are removed
//! however waiting ends (`Files` guard). The result has the start and end of
//! the output and says when a reboot is now needed (`pending_reboot`). Any exit
//! status but 0 is a failed step. Windows still open are kept in `LEFT` and
//! reaped later; they belong to the user.
use super::{Fault, Result, Turn, Value, sandbox, shell, shell_risk, shell_words};
use crate::linux::{platform, store};
use std::{
    fs,
    os::unix::process::CommandExt,
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::Mutex,
    time::{Duration, Instant},
};

const SUPPORTED: &[&str] = &[
    "konsole",
    "kwi",
    "kitty",
    "alacritty",
    "foot",
    "wezterm",
    "kgx",
    "gnome-terminal",
    "xterm",
];
const FLATPAK: &[(&str, &str)] = &[("kwi", "org.kde.kwi"), ("konsole", "org.kde.konsole")];
const WAIT: Duration = Duration::from_secs(4 * 3600);
static LEFT: Mutex<Vec<Child>> = Mutex::new(Vec::new());

fn find(name: &str) -> Option<PathBuf> {
    if let Some(found) = platform::files::program(name) {
        return Some(found);
    }
    let app = FLATPAK.iter().find(|(n, _)| *n == name)?.1;
    platform::files::program(app).or_else(|| {
        [
            platform::home().join(".local/share/flatpak/exports/bin"),
            PathBuf::from("/var/lib/flatpak/exports/bin"),
        ]
        .into_iter()
        .map(|dir| dir.join(app))
        .find(|p| p.is_file())
    })
}
fn name_of(path: &Path) -> String {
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
async fn kde_choice() -> Option<String> {
    for key in ["TerminalService", "TerminalApplication"] {
        let args = ["--file", "kdeglobals", "--group", "General", "--key", key];
        let Ok(out) = super::gate::outcome("kreadconfig6", &args, 3).await else {
            continue;
        };
        let text = String::from_utf8_lossy(&out.stdout).trim().to_owned();
        let Some(mut words) = shell_words::words(&text).filter(|w| !w.is_empty()) else {
            continue;
        };
        if Path::new(&words[0])
            .file_name()
            .is_some_and(|n| n == "flatpak")
        {
            let apps: Vec<_> = words
                .iter()
                .filter(|w| FLATPAK.iter().any(|(_, a)| a == w))
                .cloned()
                .collect();
            if !apps.is_empty() {
                words = apps;
            }
        }
        let name = name_of(Path::new(words[0].trim_end_matches(".desktop")));
        if SUPPORTED.contains(&name.as_str()) {
            return Some(name);
        }
    }
    None
}
async fn program(preferred: &str) -> Result<PathBuf> {
    if !preferred.is_empty() {
        return find(preferred).ok_or_else(|| Fault::new("unavailable", format!("the terminal chosen in the assistant's settings ({preferred}) is not installed; tell the user to choose another under Behaviour in the assistant's settings")));
    }
    let kde = kde_choice().await;
    kde.iter()
        .map(String::as_str)
        .chain(SUPPORTED.iter().copied())
        .find_map(find)
        .ok_or_else(|| Fault::new("unavailable", "no supported terminal program is installed"))
}
/// The reference's `shlex.quote`.
fn quote(word: &str) -> String {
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
/// Why a reboot is needed now, or `None`.
fn pending_reboot() -> Option<String> {
    if Path::new("/run/reboot-required").exists() {
        return Some("the system reports that a reboot is required".into());
    }
    let release = fs::read_to_string("/proc/sys/kernel/osrelease")
        .unwrap_or_default()
        .trim()
        .to_owned();
    let modules = Path::new("/usr/lib/modules");
    if release.is_empty() || modules.join(&release).is_dir() {
        return None;
    }
    let contained = std::env::var_os("container").is_some()
        || [
            "/.dockerenv",
            "/run/.containerenv",
            "/run/systemd/container",
            "/run/host/container-manager",
        ]
        .iter()
        .any(|m| Path::new(m).exists());
    let replaced = fs::read_dir(modules)
        .into_iter()
        .flatten()
        .flatten()
        .any(|e| e.path().join("modules.dep").is_file());
    (!contained && replaced)
        .then(|| format!("the running kernel ({release}) was replaced by an update"))
}
fn read_log(path: &Path) -> String {
    let text = String::from_utf8_lossy(&fs::read(path).unwrap_or_default()).into_owned();
    shell::clean(&text)
        .split('\n')
        .filter(|l| !l.starts_with("Script started on ") && !l.starts_with("Script done on "))
        .collect::<Vec<_>>()
        .join("\n")
}
struct Files(PathBuf, PathBuf);
impl Drop for Files {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
        let _ = fs::remove_file(&self.1);
    }
}
pub(super) async fn run(turn: &mut Turn, args: &Value, command: &str) -> Result<String> {
    let dir = shell::directory(&turn.chat.workspace, args)?;
    if !dir.is_dir() {
        return Err(Fault::invalid(format!(
            "the working directory {} does not exist",
            dir.display()
        )));
    }
    let config = turn.session.settings().value.clone();
    let token = &store::random_id()?[..12];
    let work = platform::runtime_root();
    store::mkdir(&work).map_err(|_| store::storage())?;
    let files = Files(
        work.join(format!("terminal-{token}.log")),
        work.join(format!("terminal-{token}.status")),
    );
    let shown = if shell_risk::raises_privileges(command) {
        command.to_owned()
    } else {
        let line = sandbox::shell(command, &dir, config.agent.local_only)?;
        line.iter()
            .map(|w| quote(&w.to_string_lossy()))
            .collect::<Vec<_>>()
            .join(" ")
    };
    let terminal = program(&config.agent.terminal).await?;
    let list = argv(&terminal, &shown, &dir, &files.0, &files.1);
    let mut window = Command::new(&list[0])
        .args(&list[1..])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .process_group(0)
        .spawn()
        .map_err(|e| Fault::failed(format!("could not open a terminal: {e}")))?;
    let started = Instant::now();
    let (outcome, succeeded) = loop {
        if files.1.exists() {
            tokio::time::sleep(Duration::from_millis(200)).await;
            let code = fs::read_to_string(&files.1).map_or("?".into(), |s| s.trim().to_owned());
            break (format!("finished with exit status {code}"), code == "0");
        }
        if matches!(window.try_wait(), Ok(Some(_))) {
            break (
                "the terminal window was closed before the command finished".to_owned(),
                false,
            );
        }
        if started.elapsed() > WAIT {
            break (
                "stopped waiting after the time limit; the terminal is still open".to_owned(),
                false,
            );
        }
        let last = read_log(&files.0)
            .lines()
            .rev()
            .map(str::trim)
            .find(|l| !l.is_empty())
            .unwrap_or("")
            .to_owned();
        let note = if last.is_empty() {
            String::new()
        } else {
            format!(" · {last}")
        };
        shell::progress(
            turn,
            &format!("Waiting for you in the terminal window{note}"),
        )
        .await?;
        tokio::time::sleep(Duration::from_millis(400)).await;
    };
    let output = read_log(&files.0).trim().to_owned();
    if let Ok(mut left) = LEFT.lock() {
        left.retain_mut(|c| matches!(c.try_wait(), Ok(None)));
        if matches!(window.try_wait(), Ok(None)) {
            left.push(window);
        }
    }
    let kept = shell::keep_head_and_tail(&output, 1500, 3500);
    let mut result = format!(
        "[{outcome}]\n{}",
        if kept.is_empty() {
            "(no output recorded)"
        } else {
            &kept
        }
    );
    if let Some(reboot) = pending_reboot() {
        result.push_str(&format!("\n[A reboot is needed: {reboot}. Tell the user.]"));
    }
    if !succeeded {
        let sudo = command
            .trim_start()
            .trim_start_matches("/usr/bin/")
            .trim_start_matches("/bin/");
        if outcome.starts_with("finished with exit status")
            && (sudo.starts_with("sudo ") || sudo.starts_with("sudo\t"))
        {
            result.push_str("\n[This command already used sudo. Report the error above. If authorization failed, stop.]");
        }
        return Err(Fault::failed(result));
    }
    Ok(result)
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
}
