//! Application tools: find installed applications, start one, show or open a location, open
//! a terminal. Port of the KDE reference's `tools/apps.py`.
//!
//! Applications come from `platform::applications` (the reference's catalogue, not the
//! search launcher's). `launch_application` takes a name the way a person says it: one match
//! is started through its `launcher`, several fail with the list so the model can pick.
//! `open_location` hands an absolute path or http(s) URL to the desktop opener, through
//! `platform::files::opener`/`web_opener`, which refuse private Happy Bot storage, executables
//! and desktop entries. `open_folder` asks the file manager over the session bus
//! (`org.freedesktop.FileManager1`), or Explorer on Windows. `terminal` holds `open_terminal`,
//! which exists on Linux only.
//!
//! Everything started goes through `actions::launch`: independent of this service,
//! with the activation token, and an immediate launcher failure is reported. The catalogue
//! read is blocking and runs on the blocking pool. Risk (`read` for the list, `change` for the
//! rest) and approval come from the catalogue and are enforced by `tools::dispatch`.
use super::super::{actions, api, platform};
use super::{Fault, Result, Value, paths, required};
use happy_bot_core::paths::is_local;
use happy_bot_platform::applications::{self, Application};
use std::path::{Component, Path, PathBuf};

#[cfg(target_os = "linux")]
#[path = "apps/terminal.rs"]
mod terminal;

pub(super) const NAMES: &[&str] = &[
    "list_applications",
    "launch_application",
    "open_folder",
    #[cfg(target_os = "linux")]
    "open_terminal",
    "open_location",
];
const MAX_LISTED: usize = 25;

/// `os.path.abspath(os.path.expanduser(raw))`: `~` is the home folder and the result is
/// normalized lexically, without resolving links.
pub(in crate::session) fn expand(raw: &str) -> PathBuf {
    let path = if raw == "~" {
        platform::home()
    } else if let Some(rest) = paths::below_home(raw) {
        platform::home().join(rest)
    } else {
        PathBuf::from(raw)
    };
    let path = if path.is_absolute() {
        path
    } else {
        std::env::current_dir().unwrap_or_default().join(path)
    };
    let mut out = PathBuf::new();
    for part in path.components() {
        match part {
            Component::Prefix(_) | Component::RootDir | Component::Normal(_) => out.push(part),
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

/// What else the model can use to answer about an application.
#[cfg(target_os = "linux")]
const ELSEWHERE: &str = " Use search_software to check availability, or set installed_only=true to check installed packages.";
#[cfg(target_os = "linux")]
const ABOUT: &str = "These are desktop launchers. To check availability, use search_software with the application's name. Use installed_only=true for its installed version or operation=remove for its removal command.";
#[cfg(windows)]
const ELSEWHERE: &str = " This list is the Start menu's.";
#[cfg(windows)]
const ABOUT: &str = "";

fn list(query: &str, apps: &[Application]) -> String {
    let matches: Vec<&Application> = if query.trim().is_empty() {
        apps.iter().collect()
    } else {
        applications::matching(query, apps)
    };
    if matches.is_empty() {
        return format!("No launchable application matches '{query}'.{ELSEWHERE}");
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
    if !ABOUT.is_empty() {
        lines.push(ABOUT.into());
    }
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
    actions::launch(applications::launcher(app)?)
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
        // Before anything looks at the path; see `happy_bot_core::paths`.
        if !is_local(Path::new(&target)) {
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
    if !is_local(&path) || !path.exists() {
        return Err(Fault::failed(format!("{} does not exist", path.display())));
    }
    show(&path).await?;
    Ok(format!("Showing {} in the file manager.", path.display()))
}
/// Open a folder in Explorer, or a file's folder with the file selected.
#[cfg(windows)]
async fn show(path: &Path) -> Result<()> {
    if platform::files::protected(path) {
        return Err(Fault::denied("Happy Bot keeps this location private."));
    }
    let location = path.to_string_lossy();
    let launch = if path.is_dir() {
        platform::files::desktop_opener(&location)?
    } else {
        platform::files::revealer(&location)
    };
    actions::launch(launch)
        .await
        .map(drop)
        .map_err(|e| Fault::failed(format!("Explorer could not show it ({})", e.error)))
}
#[cfg(target_os = "linux")]
async fn show(path: &Path) -> Result<()> {
    use super::super::bus;
    let method = if path.is_dir() {
        "ShowFolders"
    } else {
        "ShowItems"
    };
    let uri = url::Url::from_file_path(path)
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
        .map_err(|e| failed(e.to_string()))
}

/// `terminal` is the terminal program chosen in the settings, which Linux uses.
pub(super) async fn run(
    name: &str,
    args: &Value,
    #[cfg_attr(windows, expect(unused_variables))] terminal: &str,
) -> Result<String> {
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
        #[cfg(target_os = "linux")]
        "open_terminal" => {
            let folder = args["folder"]
                .as_str()
                .filter(|s| !s.is_empty())
                .unwrap_or("~");
            terminal::open(&expand(folder), terminal).await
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
        let kate = list("kate", &apps);
        assert!(
            kate.starts_with("Kate (Text Editor)  [kate.desktop]"),
            "{kate}"
        );
        #[cfg(target_os = "linux")]
        assert_eq!(
            kate,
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
        let (given, clean) = if cfg!(windows) {
            (r"C:\a\.\b\..\c", r"C:\a\c")
        } else {
            ("/a/./b/../c", "/a/c")
        };
        assert_eq!(expand(given), PathBuf::from(clean));
        assert_eq!(expand("~/x"), platform::home().join("x"));
        assert_eq!(expand("~"), platform::home());
    }
}
