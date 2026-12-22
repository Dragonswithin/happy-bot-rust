//! The office suites Happy Bot knows: which are installed, how to open a
//! file in the chosen one, how to install one per user, and the Craft
//! apps' own tool servers (reference `office_apps.py` and the tool-server
//! part of `office_craft.py`).
//!
//! A suite's app counts as installed when its program is on `PATH` or its
//! Flatpak is listed by `flatpak list` (bounded to `FLATPAK_SECONDS`).
//! Nothing here changes the system; `install_command` only returns the
//! fixed per-user command that `install` runs in a terminal the user
//! watches. The Craft command lines are probed with `--version` on every
//! use (the reference caches them per process); `craft_commands` hands them
//! to the office tools, which make files with them (`craft`).
use super::super::{app_servers, process};
use serde_json::{Value, json};
#[cfg(target_os = "linux")]
use tokio::process::Command;

pub(super) const KINDS: [&str; 3] = ["documents", "spreadsheets", "presentations"];
pub(super) const RECOMMENDED: &str = "craft";
const FLATPAK_SECONDS: u64 = 10;
const CRAFT_APPS: [&str; 3] = ["wordcraft", "gridcraft", "deckcraft"];
const CRAFT_RELEASES: &str = "https://api.github.com/repos/storytold/{app}/releases/latest";

pub(super) struct App {
    pub name: &'static str,
    pub programs: &'static [&'static str],
    pub flatpak: &'static str,
}
pub(super) struct Suite {
    pub id: &'static str,
    pub name: &'static str,
    pub about: &'static str,
    pub apps: [App; 3],
    pub install: &'static str,
    pub flathub: &'static str,
    pub link: &'static str,
}
const fn same(
    name: &'static str,
    programs: &'static [&'static str],
    flatpak: &'static str,
) -> [App; 3] {
    [
        App {
            name,
            programs,
            flatpak,
        },
        App {
            name,
            programs,
            flatpak,
        },
        App {
            name,
            programs,
            flatpak,
        },
    ]
}
pub(super) const SUITES: [Suite; 7] = [
    Suite {
        id: "craft",
        name: "Craft suite",
        about: "WordCraft, GridCraft and DeckCraft: free, open-source Word, Excel and PowerPoint alternatives. Happy Bot works inside them to make and change files.",
        apps: [
            App {
                name: "WordCraft",
                programs: &["wordcraft"],
                flatpak: "ai.storyteller.wordcraft",
            },
            App {
                name: "GridCraft",
                programs: &["gridcraft"],
                flatpak: "ai.storyteller.gridcraft",
            },
            App {
                name: "DeckCraft",
                programs: &["deckcraft"],
                flatpak: "ai.storyteller.deckcraft",
            },
        ],
        install: "craft",
        flathub: "",
        link: "",
    },
    Suite {
        id: "libreoffice",
        name: "LibreOffice",
        about: "The most complete free office suite on Linux.",
        apps: same(
            "LibreOffice",
            &["libreoffice", "soffice"],
            "org.libreoffice.LibreOffice",
        ),
        install: "flathub",
        flathub: "org.libreoffice.LibreOffice",
        link: "",
    },
    Suite {
        id: "collabora",
        name: "Collabora Office",
        about: "LibreOffice-based, with the simpler look of Collabora Online.",
        apps: same(
            "Collabora Office",
            &["collaboraoffice"],
            "com.collaboraoffice.Office",
        ),
        install: "flathub",
        flathub: "com.collaboraoffice.Office",
        link: "",
    },
    Suite {
        id: "onlyoffice",
        name: "ONLYOFFICE",
        about: "Looks like Microsoft Office and keeps its formats closely.",
        apps: same(
            "ONLYOFFICE",
            &["onlyoffice-desktopeditors"],
            "org.onlyoffice.desktopeditors",
        ),
        install: "flathub",
        flathub: "org.onlyoffice.desktopeditors",
        link: "",
    },
    Suite {
        id: "nextcloud",
        name: "Nextcloud Office Desktop",
        about: "Euro-Office on the desktop, working with your Nextcloud.",
        apps: same(
            "Nextcloud Office",
            &["nextcloud-office-nextcloudoffice"],
            "",
        ),
        install: "link",
        flathub: "",
        link: "https://nextcloud.com/office/",
    },
    Suite {
        id: "calligra",
        name: "Calligra",
        about: "KDE's own office suite.",
        apps: [
            App {
                name: "Calligra Words",
                programs: &["calligrawords"],
                flatpak: "org.kde.calligra",
            },
            App {
                name: "Calligra Sheets",
                programs: &["calligrasheets"],
                flatpak: "org.kde.calligra",
            },
            App {
                name: "Calligra Stage",
                programs: &["calligrastage"],
                flatpak: "org.kde.calligra",
            },
        ],
        install: "flathub",
        flathub: "org.kde.calligra",
        link: "",
    },
    Suite {
        id: "wps",
        name: "WPS Office",
        about: "A free (not open-source) suite close to Microsoft Office.",
        apps: [
            App {
                name: "WPS Writer",
                programs: &["wps"],
                flatpak: "com.wps.Office",
            },
            App {
                name: "WPS Spreadsheets",
                programs: &["et"],
                flatpak: "com.wps.Office",
            },
            App {
                name: "WPS Presentation",
                programs: &["wpp"],
                flatpak: "com.wps.Office",
            },
        ],
        install: "flathub",
        flathub: "com.wps.Office",
        link: "",
    },
];
pub(super) fn suite(id: &str) -> Option<&'static Suite> {
    SUITES.iter().find(|s| s.id == id)
}
pub(super) fn kind_index(kind: &str) -> Option<usize> {
    KINDS.iter().position(|k| *k == kind)
}
pub(super) async fn flatpaks() -> Vec<String> {
    let Ok(mut cmd) = process::command("flatpak") else {
        return vec![];
    };
    cmd.args(["list", "--app", "--columns=application"]);
    match process::run(&mut cmd, &[], 1024 * 1024, FLATPAK_SECONDS).await {
        Ok(out) => String::from_utf8_lossy(&out.stdout)
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty())
            .map(str::to_owned)
            .collect(),
        Err(_) => vec![],
    }
}
/// How to start `app`: its program, or `flatpak run` with file forwarding.
pub(super) fn launcher(app: &App, flatpaks: &[String]) -> Vec<String> {
    if let Some(p) = app
        .programs
        .iter()
        .find_map(|n| super::super::platform::files::program(n))
    {
        return vec![p.to_string_lossy().into_owned()];
    }
    if !app.flatpak.is_empty() && flatpaks.iter().any(|f| f == app.flatpak) {
        return ["flatpak", "run", "--file-forwarding", app.flatpak]
            .map(str::to_owned)
            .to_vec();
    }
    vec![]
}
pub(super) fn installed(flatpaks: &[String]) -> Vec<Value> {
    SUITES
        .iter()
        .map(|s| {
            let kinds: Vec<&str> = KINDS
                .iter()
                .enumerate()
                .filter(|(i, _)| !launcher(&s.apps[*i], flatpaks).is_empty())
                .map(|(_, k)| *k)
                .collect();
            json!({"id":s.id,"name":s.name,"about":s.about,"kinds":kinds,"installed":!kinds.is_empty(),
                "complete":kinds.len()==KINDS.len(),"controlled":s.id=="craft","install":s.install,
                "link":s.link,"recommended":s.id==RECOMMENDED,
                "apps":{"documents":s.apps[0].name,"spreadsheets":s.apps[1].name,"presentations":s.apps[2].name}})
        })
        .collect()
}
/// The command that opens `path` in the suite's app for `kind`.
pub(super) fn open_command(id: &str, kind: &str, path: &str, flatpaks: &[String]) -> Vec<String> {
    let (Some(s), Some(i)) = (suite(id), kind_index(kind)) else {
        return vec![];
    };
    let mut start = launcher(&s.apps[i], flatpaks);
    if start.is_empty() {
        return start;
    }
    if start[0] == "flatpak" {
        start.extend(["@@".into(), path.into(), "@@".into()]);
    } else {
        start.push(path.into());
    }
    start
}
fn shell_quote(s: &str) -> String {
    if !s.is_empty()
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || "@%+=:,./-_".contains(c))
    {
        s.into()
    } else {
        format!("'{}'", s.replace('\'', "'\"'\"'"))
    }
}
/// A per-user install command shown in a terminal; "" when Happy Bot
/// cannot install the suite (Nextcloud: its download page).
pub(super) fn install_command(id: &str) -> String {
    let Some(s) = suite(id).filter(|s| s.install != "link") else {
        return String::new();
    };
    if s.install == "flathub" {
        return format!(
            "flatpak install --user -y flathub {}",
            shell_quote(s.flathub)
        );
    }
    let mut steps = vec![
        "set -e".to_owned(),
        "work=$(mktemp -d)".into(),
        "trap 'rm -rf \"$work\"' EXIT".into(),
        "flatpak remote-add --user --if-not-exists flathub https://dl.flathub.org/repo/flathub.flatpakrepo".into(),
    ];
    for app in CRAFT_APPS {
        let api = CRAFT_RELEASES.replace("{app}", app);
        steps.push(format!("echo \"Downloading {app}…\""));
        steps.push(format!("url=$(curl -fsSL {} | grep -o '\"browser_download_url\": *\"[^\"]*-linux-x86_64\\.flatpak\"' | head -n1 | sed 's/.*\"\\(https[^\"]*\\)\"/\\1/')", shell_quote(&api)));
        steps.push("test -n \"$url\"".into());
        steps.push(format!(
            "curl -fL --proto =https -o \"$work/{app}.flatpak\" \"$url\""
        ));
        steps.push(format!("flatpak install --user -y \"$work/{app}.flatpak\""));
    }
    steps.join("\n")
}
const CRAFT_DESCRIPTIONS: [&str; 3] = [
    "WordCraft documents (.docx): open, edit, format, tables, tracked changes, save",
    "GridCraft spreadsheets (.xlsx): open, write cells, formulas, format, sort, filter, charts, save",
    "DeckCraft presentations (.pptx): open, slides, text, pictures, charts, transitions, export",
];
/// The command line of a Craft app, or none when it cannot be run. Windows has
/// no Craft apps, and nothing is started to find out.
async fn cli(app: &str, flatpaks: &[String]) -> Option<Vec<String>> {
    #[cfg(target_os = "linux")]
    return find_cli(app, flatpaks).await;
    #[cfg(windows)]
    {
        let _ = (app, flatpaks);
        None
    }
}
#[cfg(target_os = "linux")]
async fn find_cli(app: &str, flatpaks: &[String]) -> Option<Vec<String>> {
    let mut candidates = vec![];
    if let Some(native) = super::super::platform::files::program(&format!("{app}-cli")) {
        candidates.push(vec![native.to_string_lossy().into_owned()]);
    }
    if flatpaks
        .iter()
        .any(|f| *f == format!("ai.storyteller.{app}"))
    {
        candidates.push(vec![
            "flatpak".into(),
            "run".into(),
            format!("--command={app}-cli"),
            format!("ai.storyteller.{app}"),
        ]);
    }
    for c in candidates {
        let mut cmd = Command::new(&c[0]);
        cmd.args(&c[1..]).arg("--version");
        if process::run(&mut cmd, &[], 65536, 20)
            .await
            .is_ok_and(|o| o.success)
        {
            return Some(c);
        }
    }
    None
}
/// The Craft apps' MCP servers as on-demand tool servers.
pub(super) async fn craft_servers(flatpaks: &[String]) -> serde_json::Map<String, Value> {
    let mut found = serde_json::Map::new();
    for (app, description) in CRAFT_APPS.iter().zip(CRAFT_DESCRIPTIONS) {
        if let Some(c) = cli(app, flatpaks).await {
            let mut args: Vec<String> = c[1..].to_vec();
            args.push("mcp".into());
            found.insert((*app).into(), app_servers::entry(&c[0], &args, description));
        }
    }
    found
}
/// Every Craft command line, in `KINDS` order, when all of them run (Happy
/// Bot can work inside the suite); none otherwise (reference `available`).
pub(super) async fn craft_commands(flatpaks: &[String]) -> Option<[Vec<String>; 3]> {
    let mut found = vec![];
    for app in CRAFT_APPS {
        found.push(cli(app, flatpaks).await?);
    }
    found.try_into().ok()
}
/// Whether every Craft command line runs.
pub(super) async fn craft_available(flatpaks: &[String]) -> bool {
    craft_commands(flatpaks).await.is_some()
}
/// Whether a tool server is one `craft_servers` added.
pub(super) fn is_craft_server(name: &str, entry: &Value) -> bool {
    let args: Vec<&str> = entry["args"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .collect();
    CRAFT_APPS.contains(&name)
        && args.last() == Some(&"mcp")
        && (std::path::Path::new(entry["command"].as_str().unwrap_or_default())
            .file_name()
            .is_some_and(|n| *n == *format!("{name}-cli"))
            || args.contains(&format!("--command={name}-cli").as_str()))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn commands_and_recognition() {
        assert_eq!(
            install_command("libreoffice"),
            "flatpak install --user -y flathub org.libreoffice.LibreOffice"
        );
        assert_eq!(install_command("nextcloud"), "");
        assert!(
            install_command("craft")
                .contains("curl -fL --proto =https -o \"$work/deckcraft.flatpak\"")
        );
        let flatpaks = vec!["org.onlyoffice.desktopeditors".to_owned()];
        assert_eq!(
            open_command("onlyoffice", "documents", "/a b.docx", &flatpaks),
            [
                "flatpak",
                "run",
                "--file-forwarding",
                "org.onlyoffice.desktopeditors",
                "@@",
                "/a b.docx",
                "@@"
            ]
        );
        assert!(is_craft_server(
            "gridcraft",
            &json!({"command":"/usr/bin/gridcraft-cli","args":["mcp"]})
        ));
        assert!(is_craft_server(
            "gridcraft",
            &json!({"command":"flatpak","args":["run","--command=gridcraft-cli","ai.storyteller.gridcraft","mcp"]})
        ));
        assert!(!is_craft_server(
            "gridcraft",
            &json!({"command":"/usr/bin/other","args":["mcp"]})
        ));
    }
}
