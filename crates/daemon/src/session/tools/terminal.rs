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
//! however waiting ends. The result has the start and end of the output
//! and says when a reboot is now needed. Any nonzero status is a failed step.
use super::{Fault, Result, Turn, Value, sandbox, shell, shell_risk, shell_words};
use crate::session::{
    platform,
    terminal::{FLATPAK, Outcome, Window, name_of, quote},
};
use std::{
    fs,
    path::{Path, PathBuf},
    time::Duration,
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
fn clean_log(text: &str) -> String {
    shell::clean(text)
        .split('\n')
        .filter(|l| !l.starts_with("Script started on ") && !l.starts_with("Script done on "))
        .collect::<Vec<_>>()
        .join("\n")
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
    let window = Window::open(&terminal, &shown, &dir)?;
    let outcome = loop {
        if let Some(result) = window.outcome() {
            break result;
        }
        let last = clean_log(&window.recent())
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
    let output = clean_log(&window.transcript());
    let kept = shell::keep_head_and_tail(output.trim(), 1500, 3500);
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
    if !matches!(outcome, Outcome::Finished(0)) {
        let sudo = command
            .trim_start()
            .trim_start_matches("/usr/bin/")
            .trim_start_matches("/bin/");
        if matches!(outcome, Outcome::Finished(_))
            && (sudo.starts_with("sudo ") || sudo.starts_with("sudo\t"))
        {
            result.push_str("\n[This command already used sudo. Report the error above. If authorization failed, stop.]");
        }
        return Err(Fault::failed(result));
    }
    Ok(result)
}
