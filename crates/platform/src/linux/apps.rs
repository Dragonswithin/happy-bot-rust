//! Application identity and terminal discovery for desktop context features.
//!
//! The daemon learns a window's resource class from the compositor and asks
//! here how people know that application: the `Name` and `Icon` of the main
//! group of its desktop entry under `XDG_DATA_HOME` and `XDG_DATA_DIRS`,
//! falling back to a readable form of the class. `is_terminal` decides whether
//! pasting into a window could run text as a command, matching only whole
//! parts of an application ID so KWin's own `org.kde.kwin…` windows never count
//! as the Kwi terminal. `find_terminal` and `terminal_command` build the argument
//! list that shows a command in a visible terminal and keeps the window open.
//!
//! Every function only reads files or `PATH`; nothing is launched here. Missing
//! or unreadable entries yield empty results rather than errors. Reads are
//! small and bounded, so callers may use them on a blocking worker.
use super::{home, read_regular};
use std::{
    env,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
};

/// Terminals Happy Bot can open, in automatic preference order.
pub const TERMINALS: [&str; 9] = [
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
const FLATPAK_TERMINALS: [(&str, &str); 2] =
    [("kwi", "org.kde.kwi"), ("konsole", "org.kde.konsole")];
/// Window application IDs that belong to terminals, for paste refusal.
const TERMINAL_APPS: [&str; 14] = [
    "konsole",
    "yakuake",
    "kwi",
    "kitty",
    "alacritty",
    "foot",
    "wezterm",
    "gnome-terminal",
    "xterm",
    "terminator",
    "tilix",
    "ghostty",
    "ptyxis",
    "kgx",
];

fn data_dirs() -> Vec<PathBuf> {
    let mut dirs = vec![super::xdg("XDG_DATA_HOME", &home().join(".local/share"))];
    let shared = env::var("XDG_DATA_DIRS")
        .ok()
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| "/usr/local/share:/usr/share".into());
    dirs.extend(
        shared
            .split(':')
            .map(PathBuf::from)
            .filter(|p| p.is_absolute()),
    );
    dirs
}

/// `(Name, Icon)` from the `[Desktop Entry]` group of the entry named after a
/// window class, trying the class as given and then in lower case.
pub fn application_entry(class: &str) -> Option<(String, String)> {
    let class = class.trim();
    if class.is_empty() || class.contains(['/', '\0']) || class.starts_with('.') {
        return None;
    }
    for dir in data_dirs() {
        for candidate in [class.to_owned(), class.to_lowercase()] {
            let path = dir
                .join("applications")
                .join(format!("{candidate}.desktop"));
            let Ok(bytes) = read_regular(&path, 512 * 1024) else {
                continue;
            };
            let text = String::from_utf8_lossy(&bytes);
            let (mut name, mut icon) = (None, None);
            let mut main = false;
            for line in text.lines() {
                if line.starts_with('[') {
                    if main {
                        break; // Action groups have their own Name and Icon.
                    }
                    main = line.trim() == "[Desktop Entry]";
                    continue;
                }
                if !main {
                    continue;
                }
                if let Some((key, value)) = line.split_once('=') {
                    match key {
                        "Name" if name.is_none() => name = Some(value.trim().to_owned()),
                        "Icon" if icon.is_none() => icon = Some(value.trim().to_owned()),
                        _ => {}
                    }
                }
            }
            return Some((name.unwrap_or_default(), icon.unwrap_or_default()));
        }
    }
    None
}

/// A window's application as people know it: its desktop entry's `Name`, else
/// the last dotted part of the class with dashes as spaces, capitalized.
pub fn application_name(class: &str) -> String {
    let class = class.trim();
    if class.is_empty() {
        return String::new();
    }
    if let Some((name, _)) = application_entry(class).filter(|(n, _)| !n.is_empty()) {
        return name;
    }
    let last = class.rsplit('.').next().unwrap_or(class).replace('-', " ");
    let mut chars = last.chars();
    chars.next().map_or_else(String::new, |c| {
        c.to_uppercase().collect::<String>() + &chars.as_str().to_lowercase()
    })
}

/// Whether a window's application ID names a terminal as a whole part.
pub fn is_terminal(app: &str) -> bool {
    let app = app.to_lowercase();
    let separator = |c: char| matches!(c, '.' | '/' | '_' | '-');
    TERMINAL_APPS.iter().any(|name| {
        app.match_indices(name).any(|(at, _)| {
            let before = app[..at].chars().next_back();
            let after = app[at + name.len()..].chars().next();
            before.is_none_or(separator) && after.is_none_or(separator)
        })
    })
}

fn executable(path: &Path) -> bool {
    path.metadata()
        .is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
}
/// A supported terminal's program on `PATH`, else its Flatpak launcher.
pub fn find_terminal(name: &str) -> Option<PathBuf> {
    if !TERMINALS.contains(&name) {
        return None;
    }
    if let Some(found) = super::files::program(name) {
        return Some(found);
    }
    let app = FLATPAK_TERMINALS.iter().find(|(n, _)| *n == name)?.1;
    super::files::program(app).or_else(|| {
        [
            home().join(".local/share/flatpak/exports/bin"),
            PathBuf::from("/var/lib/flatpak/exports/bin"),
        ]
        .into_iter()
        .map(|dir| dir.join(app))
        .find(|p| executable(p))
    })
}
/// The supported name for a terminal path ("…/exports/bin/org.kde.kwi" is "kwi").
pub fn terminal_name(path: &Path) -> String {
    let base = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    FLATPAK_TERMINALS
        .iter()
        .find(|(_, app)| *app == base)
        .map_or(base, |(name, _)| (*name).to_owned())
}
/// Quote one shell word the way Python's `shlex.quote` does.
pub fn shell_quote(word: &str) -> String {
    if !word.is_empty()
        && word
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "@%+=:,./-_".contains(c))
    {
        return word.to_owned();
    }
    format!("'{}'", word.replace('\'', "'\"'\"'"))
}
/// Arguments that open `terminal` running `command` in `directory` and keep
/// the window open after it ends, waiting for a key press.
pub fn terminal_command(terminal: &Path, command: &str, directory: &str) -> Vec<String> {
    let script = format!(
        "cd {} || exit 1; {command}\nstatus=$?\necho; echo \"Finished with exit status $status.\"; read -r -n 1 -s -p 'Press any key to close this window.'; exit $status",
        shell_quote(directory)
    );
    let program = terminal.to_string_lossy().into_owned();
    let tail = ["bash".to_owned(), "-c".into(), script];
    let head: Vec<String> = match terminal_name(terminal).as_str() {
        "konsole" => vec![program, "--separate".into(), "-e".into()],
        "gnome-terminal" | "kgx" => vec![program, "--".into()],
        "kitty" | "foot" => vec![program],
        "wezterm" => vec![program, "start".into(), "--".into()],
        _ => vec![program, "-e".into()],
    };
    head.into_iter().chain(tail).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn terminals_match_whole_parts_only() {
        for app in [
            "org.kde.konsole",
            "gnome-terminal-server",
            "kitty",
            "org.kde.kwi",
        ] {
            assert!(is_terminal(app), "{app}");
        }
        for app in [
            "org.kde.kwin",
            "kwin_wayland",
            "org.kde.kate",
            "footnote",
            "",
        ] {
            assert!(!is_terminal(app), "{app}");
        }
    }
    #[test]
    fn quoting_and_terminal_arguments() {
        assert_eq!(shell_quote("plain-name_1.2"), "plain-name_1.2");
        assert_eq!(shell_quote("it's"), "'it'\"'\"'s'");
        assert_eq!(shell_quote(""), "''");
        let args = terminal_command(Path::new("/usr/bin/konsole"), "flatpak update x", "/home/u");
        assert_eq!(&args[..4], ["/usr/bin/konsole", "--separate", "-e", "bash"]);
        assert!(args[5].starts_with("cd /home/u || exit 1; flatpak update x\n"));
        let kitty = terminal_command(Path::new("/bin/kitty"), "true", "/");
        assert_eq!(&kitty[..2], ["/bin/kitty", "bash"]);
        assert_eq!(
            terminal_name(Path::new("/x/exports/bin/org.kde.kwi")),
            "kwi"
        );
    }
    #[test]
    fn readable_fallback_name() {
        assert_eq!(application_name("org.example.text-editor"), "Text editor");
        assert_eq!(application_name(" "), "");
    }
}
