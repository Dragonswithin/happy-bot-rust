//! Application tools: find installed applications, start one, show or open a location, open
//! a terminal. Port of the KDE reference's `tools/apps.py`.
//!
//! Applications come from `platform::applications` (the reference's catalogue, not the
//! search launcher's). `launch_application` takes a name the way a person says it: one match
//! is started through `gio launch`, several fail with the list so the model can pick.
//! `open_location` hands an absolute path or http(s) URL to the desktop opener, through
//! `platform::files::opener`/`web_opener`, which refuse private Happy Bot storage, executables
//! and desktop entries. `open_folder` asks the file manager over the session bus
//! (`org.freedesktop.FileManager1`). `open_terminal` opens the terminal chosen under Behaviour
//! (`agent.terminal`), else KDE's default terminal when it is supported, else the first
//! supported one installed, Flatpak launchers included.
//!
//! Everything started goes through `actions::launch`: detached into its own process group,
//! with the activation token, and an immediate launcher failure is reported. The catalogue
//! read is blocking and runs on the blocking pool. Risk (`read` for the list, `change` for the
//! rest) and approval come from the catalogue and are enforced by `tools::dispatch`.
use super::super::{actions, api, bus, platform};
use super::{Fault, Result, Value, host, required};
use happy_bot_platform::applications::{self, Application};
use std::path::{Component, Path, PathBuf};

pub(super) const NAMES: &[&str] = &[
    "list_applications",
    "launch_application",
    "open_folder",
    "open_terminal",
    "open_location",
];
const MAX_LISTED: usize = 25;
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

/// `os.path.abspath(os.path.expanduser(raw))`: `~` is the home folder and the result is
/// normalized lexically, without resolving links.
pub(super) fn expand(raw: &str) -> PathBuf {
    let path = if raw == "~" {
        platform::home()
    } else if let Some(rest) = raw.strip_prefix("~/") {
        platform::home().join(rest)
    } else {
        PathBuf::from(raw)
    };
    let path = if path.is_absolute() {
        path
    } else {
        std::env::current_dir().unwrap_or_default().join(path)
    };
    let mut out = PathBuf::from("/");
    for part in path.components() {
        match part {
            Component::Normal(p) => out.push(p),
            Component::ParentDir => {
                out.pop();
            }
            _ => (),
        }
    }
    out
}

/// The installed applications, read on the blocking pool.
pub(super) async fn catalogue() -> Result<Vec<Application>> {
    api::blocking(|| Ok(applications::installed())).await
}

fn list(query: &str, apps: &[Application]) -> String {
    let matches: Vec<&Application> = if query.trim().is_empty() {
        apps.iter().collect()
    } else {
        applications::matching(query, apps)
    };
    if matches.is_empty() {
        return format!(
            "No launchable application matches '{query}'. Use search_software to check availability, \
             or set installed_only=true to check installed packages."
        );
    }
    let mut lines: Vec<String> = matches
        .iter()
        .take(MAX_LISTED)
        .map(|app| {
            let generic = if app.generic.is_empty() {
                String::new()
            } else {
                format!(" ({})", app.generic)
            };
            format!("{}{generic}  [{}]", app.name, app.id)
        })
        .collect();
    if matches.len() > MAX_LISTED {
        lines.push(format!(
            "[{} more; give a query to narrow down]",
            matches.len() - MAX_LISTED
        ));
    }
    lines.push(
        "These are desktop launchers. To check availability, use search_software with the application's \
         name. Use installed_only=true for its installed version or operation=remove for its removal command."
            .into(),
    );
    lines.join("\n")
}

/// Start the one installed application matching `name` (`applications::matching`);
/// also the fallback of `notifications::open` for a notification that is gone.
pub(super) async fn launch_application(name: &str) -> Result<String> {
    let apps = catalogue().await?;
    let matches = applications::matching(name, &apps);
    let app = match matches.as_slice() {
        [] => {
            return Err(Fault::failed(format!(
                "no installed application matches '{name}'. Use list_applications to see what exists."
            )));
        }
        [one] => *one,
        many => {
            let options = many
                .iter()
                .take(10)
                .map(|a| format!("{} [{}]", a.name, a.id))
                .collect::<Vec<_>>()
                .join(", ");
            return Err(Fault::failed(format!(
                "several applications match '{name}': {options}. Give the exact name or id."
            )));
        }
    };
    let gio = platform::files::program("gio").ok_or_else(|| {
        Fault::failed("the 'gio' command is not installed, so applications cannot be started")
    })?;
    let mut cmd = std::process::Command::new(gio);
    cmd.arg("launch").arg(&app.path);
    actions::launch(cmd)
        .await
        .map_err(|e| Fault::failed(format!("could not start {}: {}", app.name, e.error)))?;
    Ok(format!("Started {}.", app.name))
}

async fn open_location(raw: &str) -> Result<String> {
    let location = raw.trim();
    let target = if location.starts_with('~') {
        expand(location).to_string_lossy().into_owned()
    } else {
        location.to_owned()
    };
    let cmd = if target.starts_with("http://") || target.starts_with("https://") {
        platform::files::web_opener(&target)?
    } else {
        if !target.starts_with('/') {
            return Err(Fault::failed(
                "only files, folders and web links can be opened",
            ));
        }
        if !Path::new(&target).exists() {
            return Err(Fault::failed(format!("{target} no longer exists")));
        }
        platform::files::opener(&target, None)?.0
    };
    actions::launch(cmd)
        .await
        .map_err(|e| Fault::failed(format!("could not open {target}: {}", e.error)))?;
    Ok(format!("Opened {location}."))
}

async fn open_folder(raw: &str) -> Result<String> {
    let path = expand(raw.trim());
    if !path.exists() {
        return Err(Fault::failed(format!("{} does not exist", path.display())));
    }
    let method = if path.is_dir() {
        "ShowFolders"
    } else {
        "ShowItems"
    };
    let uri = url::Url::from_file_path(&path)
        .map_err(|_| Fault::failed(format!("{} does not exist", path.display())))?;
    let failed = |e: String| {
        Fault::failed(format!(
            "the file manager could not be asked to show it ({e})"
        ))
    };
    let proxy = bus::proxy(
        "org.freedesktop.FileManager1",
        "/org/freedesktop/FileManager1",
        "org.freedesktop.FileManager1",
    )
    .await
    .map_err(|e| failed(e.message))?;
    proxy
        .call::<_, _, ()>(method, &(vec![uri.as_str()], ""))
        .await
        .map_err(|e| failed(e.to_string()))?;
    Ok(format!("Showing {} in the file manager.", path.display()))
}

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

async fn open_terminal(folder: &str, preferred: &str) -> Result<String> {
    let folder = expand(folder);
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
            cmd.arg("--workdir").arg(&folder);
        }
        "gnome-terminal" | "kgx" => {
            cmd.arg(format!("--working-directory={}", folder.display()));
        }
        _ => (),
    }
    cmd.current_dir(&folder);
    actions::launch(cmd)
        .await
        .map_err(|e| Fault::failed(format!("could not open a terminal: {}", e.error)))?;
    Ok(format!("Opened a terminal in {}.", folder.display()))
}

pub(super) async fn run(name: &str, args: &Value, terminal: &str) -> Result<String> {
    match name {
        "list_applications" => {
            let apps = catalogue().await?;
            Ok(list(args["query"].as_str().unwrap_or_default(), &apps))
        }
        "launch_application" => {
            let wanted = args["name"].as_str().unwrap_or_default().trim();
            if wanted.is_empty() {
                return Err(Fault::failed("'name' is required"));
            }
            launch_application(wanted).await
        }
        "open_location" => open_location(args["location"].as_str().unwrap_or_default()).await,
        "open_folder" => open_folder(required(args, "path")?).await,
        "open_terminal" => {
            let folder = args["folder"]
                .as_str()
                .filter(|s| !s.is_empty())
                .unwrap_or("~");
            open_terminal(folder, terminal).await
        }
        _ => Err(Fault::invalid("That tool is unavailable.")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn app(name: &str, generic: &str) -> Application {
        Application {
            id: format!("{}.desktop", name.to_lowercase()),
            name: name.into(),
            generic: generic.into(),
            keywords: String::new(),
            comment: String::new(),
            path: PathBuf::from("/x"),
        }
    }

    #[test]
    fn listing_matches_the_reference_text() {
        let apps = vec![app("Kate", "Text Editor"), app("Konsole", "")];
        assert_eq!(
            list("kate", &apps),
            "Kate (Text Editor)  [kate.desktop]\nThese are desktop launchers. To check availability, use \
             search_software with the application's name. Use installed_only=true for its installed \
             version or operation=remove for its removal command."
        );
        assert!(list("nothing", &apps).starts_with("No launchable application matches 'nothing'."));
        let many: Vec<_> = (0..30).map(|i| app(&format!("App{i:02}"), "")).collect();
        assert!(list("", &many).contains("[5 more; give a query to narrow down]"));
    }

    #[test]
    fn paths_expand_like_the_reference() {
        assert_eq!(expand("/a/./b/../c"), PathBuf::from("/a/c"));
        assert_eq!(expand("~"), platform::home());
        assert_eq!(
            terminal_name(Path::new("/x/exports/bin/org.kde.kwi")),
            "kwi"
        );
    }
}
