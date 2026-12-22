//! Open a terminal window for the user on Linux (`open_terminal`).
//!
//! The terminal is the one chosen under Behaviour (`agent.terminal`), else
//! KDE's default terminal when it is supported, else the first supported one
//! installed, Flatpak launchers included. It is started through
//! `actions::launch`, so it does not end with this service. `apps` checks the
//! arguments and calls `open`.
use super::super::super::{actions, platform};
use super::super::{Fault, Result, host};
use std::path::{Path, PathBuf};

const SUPPORTED_TERMINALS: [&str; 9] = [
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

/// A supported terminal's program on `PATH`, else its Flatpak launcher.
fn find_terminal(name: &str) -> Option<PathBuf> {
    let found = platform::files::program(name);
    let app = match name {
        "kwi" => "org.kde.kwi",
        "konsole" => "org.kde.konsole",
        _ => return found,
    };
    found.or_else(|| platform::files::program(app)).or_else(|| {
        [
            platform::home().join(".local/share/flatpak/exports/bin"),
            PathBuf::from("/var/lib/flatpak/exports/bin"),
        ]
        .into_iter()
        .map(|dir| dir.join(app))
        .find(|p| p.is_file())
    })
}

/// The supported name for a terminal's path (`…/exports/bin/org.kde.kwi` is `kwi`).
fn terminal_name(path: &Path) -> String {
    let base = path
        .file_name()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    match base.as_str() {
        "org.kde.kwi" => "kwi".into(),
        "org.kde.konsole" => "konsole".into(),
        _ => base,
    }
}

/// KDE's default terminal (System Settings, Default Applications) when it is supported.
async fn kde_terminal() -> Option<String> {
    for key in ["TerminalService", "TerminalApplication"] {
        let ran = host::run(
            &[
                "kreadconfig6",
                "--file",
                "kdeglobals",
                "--group",
                "General",
                "--key",
                key,
            ],
            3,
        )
        .await;
        let mut words: Vec<&str> = ran.stdout.split_whitespace().collect();
        if words.is_empty() {
            continue;
        }
        if Path::new(words[0])
            .file_name()
            .is_some_and(|n| n == "flatpak")
        {
            let apps: Vec<&str> = words
                .iter()
                .copied()
                .filter(|w| matches!(*w, "org.kde.kwi" | "org.kde.konsole"))
                .collect();
            if !apps.is_empty() {
                words = apps;
            }
        }
        let name = terminal_name(Path::new(words[0].trim_end_matches(".desktop")));
        if SUPPORTED_TERMINALS.contains(&name.as_str()) {
            return Some(name);
        }
    }
    None
}

async fn terminal_program(preferred: &str) -> Result<PathBuf> {
    if !preferred.is_empty() {
        return find_terminal(preferred).ok_or_else(|| {
            Fault::failed(format!(
                "the terminal chosen in the assistant's settings ({preferred}) is not installed; \
                 tell the user to choose another under Behaviour in the assistant's settings"
            ))
        });
    }
    let kde = kde_terminal().await;
    kde.iter()
        .map(String::as_str)
        .chain(SUPPORTED_TERMINALS)
        .find_map(find_terminal)
        .ok_or_else(|| Fault::failed("no supported terminal program is installed"))
}

/// Open a terminal window in `folder`; `preferred` names one, or is empty.
pub(super) async fn open(folder: &Path, preferred: &str) -> Result<String> {
    if !folder.is_dir() {
        return Err(Fault::failed(format!(
            "{} is not a folder",
            folder.display()
        )));
    }
    let terminal = terminal_program(preferred).await?;
    let mut cmd = std::process::Command::new(&terminal);
    match terminal_name(&terminal).as_str() {
        "konsole" | "kwi" => {
            cmd.arg("--workdir").arg(folder);
        }
        "gnome-terminal" | "kgx" => {
            cmd.arg(format!("--working-directory={}", folder.display()));
        }
        _ => (),
    }
    cmd.current_dir(folder);
    actions::launch(cmd)
        .await
        .map_err(|e| Fault::failed(format!("could not open a terminal: {}", e.error)))?;
    Ok(format!("Opened a terminal in {}.", folder.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_flatpak_launcher_has_the_name_of_its_terminal() {
        assert_eq!(
            terminal_name(Path::new("/x/exports/bin/org.kde.kwi")),
            "kwi"
        );
        assert_eq!(terminal_name(Path::new("/usr/bin/kitty")), "kitty");
    }
}
