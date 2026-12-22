//! The applications and settings pages a search can find on Windows.
//!
//! `linux/catalog.rs` offers the same functions to the shared `quick` module,
//! which ranks the entries and asks again before a launch. Applications come
//! from the folder behind the Start menu's list, which holds ordinary programs
//! and those from the Microsoft Store alike. Each has an ID that Windows also
//! accepts to start it, so no command line is ever read. Settings pages have
//! documented addresses (learn.microsoft.com, "Launch Windows Settings").
use super::{com, launch::Launch};
use crate::quick::Entry;
use happy_bot_core::search::{Action, ActionType, Outcome, Quick};
use windows::{
    Win32::UI::Shell::{
        BHID_EnumItems, FOLDERID_AppsFolder, IEnumShellItems, IShellItem, KF_FLAG_DEFAULT,
        SHGetKnownFolderItem, SIGDN_NORMALDISPLAY, SIGDN_PARENTRELATIVEPARSING,
    },
    core::Result,
};

/// Where Windows finds an application by its ID. The app draws the icon of an
/// entry from the same address (desktop/bridge/winhost.cpp).
pub(super) const APPLICATIONS: &str = r"shell:AppsFolder\";
const SETTINGS: &str = "ms-settings:";

/// Settings pages: title, address, icon, and other words people use for them.
const PAGES: &[(&str, &str, &str, &str)] = &[
    (
        "About this PC",
        "about",
        "computer",
        "system version name specifications",
    ),
    (
        "Accessibility",
        "easeofaccess-display",
        "preferences-desktop-accessibility",
        "ease of access text size",
    ),
    (
        "Airplane mode",
        "network-airplanemode",
        "network-wireless",
        "flight offline",
    ),
    (
        "Background",
        "personalization-background",
        "preferences-desktop-wallpaper",
        "wallpaper desktop picture",
    ),
    (
        "Bluetooth & devices",
        "bluetooth",
        "preferences-system-bluetooth",
        "pair headphones",
    ),
    ("Camera", "camera", "camera-web", "webcam"),
    ("Clipboard", "clipboard", "edit-paste", "copy history"),
    (
        "Colors",
        "colors",
        "preferences-desktop-color",
        "dark mode light accent theme",
    ),
    (
        "Date & time",
        "dateandtime",
        "preferences-system-time",
        "clock timezone",
    ),
    (
        "Default apps",
        "defaultapps",
        "preferences-desktop-default-applications",
        "browser open with",
    ),
    (
        "Display",
        "display",
        "preferences-desktop-display",
        "screen monitor resolution scale brightness",
    ),
    (
        "Ethernet",
        "network-ethernet",
        "network-wired",
        "network cable lan",
    ),
    (
        "Focus",
        "quiethours",
        "notifications-disabled",
        "do not disturb assist quiet",
    ),
    ("Fonts", "fonts", "preferences-desktop-font", "typeface"),
    (
        "Installed apps",
        "appsfeatures",
        "applications-all",
        "uninstall remove programs features",
    ),
    (
        "Keyboard accessibility",
        "easeofaccess-keyboard",
        "preferences-desktop-keyboard",
        "sticky keys",
    ),
    (
        "Language & region",
        "regionlanguage",
        "preferences-desktop-locale",
        "locale format",
    ),
    (
        "Location privacy",
        "privacy-location",
        "preferences-system-privacy",
        "gps",
    ),
    (
        "Lock screen",
        "lockscreen",
        "preferences-desktop-screensaver",
        "screensaver",
    ),
    (
        "Microphone privacy",
        "privacy-microphone",
        "audio-input-microphone",
        "permission",
    ),
    (
        "Mobile hotspot",
        "network-mobilehotspot",
        "network-wireless-hotspot",
        "tethering share",
    ),
    (
        "Mouse",
        "mousetouchpad",
        "preferences-desktop-mouse",
        "pointer cursor",
    ),
    (
        "Multitasking",
        "multitasking",
        "preferences-system-windows",
        "snap virtual desktops",
    ),
    (
        "Network & internet",
        "network-status",
        "preferences-system-network",
        "connection",
    ),
    (
        "Night light",
        "nightlight",
        "redshift-status-on",
        "blue warm",
    ),
    (
        "Notifications",
        "notifications",
        "preferences-desktop-notification",
        "alerts banners",
    ),
    (
        "Power & battery",
        "powersleep",
        "preferences-system-power-management",
        "sleep energy",
    ),
    ("Printers & scanners", "printers", "printer", "print queue"),
    (
        "Proxy",
        "network-proxy",
        "preferences-system-network-proxy",
        "network",
    ),
    ("Recovery", "recovery", "system-reboot", "reset restore"),
    (
        "Remote Desktop",
        "remotedesktop",
        "preferences-system-network-remote",
        "rdp",
    ),
    (
        "Search permissions",
        "search-permissions",
        "preferences-desktop-search",
        "safe search history",
    ),
    (
        "Sign-in options",
        "signinoptions",
        "preferences-desktop-user-password",
        "password pin hello fingerprint",
    ),
    (
        "Sound",
        "sound",
        "preferences-desktop-sound",
        "audio volume speaker microphone output input",
    ),
    (
        "Start menu",
        "personalization-start",
        "preferences-desktop-launch-feedback",
        "pinned recommended",
    ),
    (
        "Startup apps",
        "startupapps",
        "preferences-system-startup",
        "autostart login",
    ),
    (
        "Storage",
        "storagesense",
        "drive-harddisk",
        "disk space cleanup",
    ),
    (
        "Taskbar",
        "taskbar",
        "preferences-desktop-plasma",
        "tray icons",
    ),
    (
        "Themes",
        "themes",
        "preferences-desktop-theme",
        "appearance",
    ),
    (
        "Touchpad",
        "devices-touchpad",
        "input-touchpad",
        "gestures scroll",
    ),
    (
        "Troubleshoot",
        "troubleshoot",
        "tools-report-bug",
        "problem fix",
    ),
    (
        "Typing",
        "typing",
        "preferences-desktop-keyboard",
        "keyboard autocorrect",
    ),
    (
        "Volume mixer",
        "apps-volume",
        "audio-volume-high",
        "sound audio",
    ),
    ("VPN", "network-vpn", "network-vpn", "private network"),
    (
        "Wi-Fi",
        "network-wifi",
        "network-wireless",
        "wireless wlan network",
    ),
    (
        "Windows Security",
        "windowsdefender",
        "security-high",
        "defender virus firewall",
    ),
    (
        "Windows Update",
        "windowsupdate",
        "system-software-update",
        "updates patches",
    ),
    (
        "Your info",
        "yourinfo",
        "preferences-desktop-user",
        "account profile",
    ),
];

fn entry(kind: ActionType, target: String, title: &str, icon: String, words: &str) -> Entry {
    Entry {
        words: caseless::default_case_fold_str(&format!("{title} {words}")),
        name: caseless::default_case_fold_str(title),
        result: Quick {
            id: format!("windows:{target}"),
            kind: "quick",
            title: title.to_owned(),
            subtitle: if kind == ActionType::Launch {
                "Application".to_owned()
            } else {
                "Windows Settings".to_owned()
            },
            icon,
            action: Action { kind, target },
        },
    }
}

pub(crate) fn catalog() -> Vec<Entry> {
    let _com = com::Apartment::enter();
    let applications = applications().unwrap_or_else(|e| {
        eprintln!("The Start menu could not be read. {e}");
        Vec::new()
    });
    let applications = applications.into_iter();
    let applications = applications.map(|(name, id)| {
        let icon = format!("{APPLICATIONS}{id}");
        entry(ActionType::Launch, id, &name, icon, "")
    });
    let settings = PAGES.iter().map(|(title, page, icon, words)| {
        let target = format!("{SETTINGS}{page}");
        entry(ActionType::Settings, target, title, (*icon).into(), words)
    });
    applications.chain(settings).collect()
}

/// Names and IDs of everything the Start menu lists, except its links to web
/// pages. The caller has entered an apartment.
pub(super) fn applications() -> Result<Vec<(String, String)>> {
    let mut found = Vec::new();
    // SAFETY: the interfaces are owned here, and Windows fills one place at a
    // time and tells whether it did. `text` frees each name.
    unsafe {
        let folder: IShellItem = SHGetKnownFolderItem(&FOLDERID_AppsFolder, KF_FLAG_DEFAULT, None)?;
        let items: IEnumShellItems = folder.BindToHandler(None, &BHID_EnumItems)?;
        while found.len() < 4096 {
            let mut item = [None];
            let mut count = 0;
            items.Next(&mut item, Some(&mut count))?;
            let [Some(item)] = item else { break };
            let name = |form| item.GetDisplayName(form).ok().and_then(com::text);
            if let (Some(name), Some(id)) =
                (name(SIGDN_NORMALDISPLAY), name(SIGDN_PARENTRELATIVEPARSING))
                && !name.is_empty()
                && !id.is_empty()
                && !id.contains("://")
            {
                found.push((name, id));
            }
        }
    }
    Ok(found)
}

/// How to start an entry that is still in the catalog.
pub(crate) fn start(action: &Action) -> Outcome<Launch> {
    Ok(Launch::open(&if action.kind == ActionType::Launch {
        format!("{APPLICATIONS}{}", action.target)
    } else {
        action.target.clone()
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn settings_pages_are_told_apart() {
        let entries = catalog();
        let settings: Vec<_> = entries
            .iter()
            .filter(|e| e.result.action.kind == ActionType::Settings)
            .collect();
        assert_eq!(settings.len(), PAGES.len());
        let titles: HashSet<_> = settings.iter().map(|e| &e.name).collect();
        let targets: HashSet<_> = settings.iter().map(|e| &e.result.action.target).collect();
        assert_eq!((titles.len(), targets.len()), (PAGES.len(), PAGES.len()));
        assert!(targets.iter().all(|t| t.starts_with(SETTINGS)));
        let display = settings.iter().find(|e| e.name == "display").unwrap();
        assert!(display.words.contains("brightness"));
    }

    /// What else a process does must not shorten the list. Each state is tried
    /// in a process of its own, because Windows remembers things in a process.
    #[test]
    fn the_list_stays_complete_whatever_happened_before() {
        const STATE: &str = "HAPPY_BOT_TEST_STATE";
        let read = || {
            let count = || {
                let _com = com::Apartment::enter();
                applications().map_or(0, |list| list.len())
            };
            std::thread::spawn(count).join().unwrap()
        };
        if let Ok(state) = std::env::var(STATE) {
            let (name, file) = state.split_once('|').unwrap();
            match name {
                "searched" => drop(super::super::index::find("letter", 5)),
                "recent" => drop(super::super::recent::documents()),
                "networks" => drop(super::super::surroundings::networks()),
                "bluetooth" => drop(super::super::surroundings::bluetooth()),
                "notices" => drop(super::super::notice::allowed()),
                "threads" => {
                    read();
                    let (ready, wait) = std::sync::mpsc::channel();
                    std::thread::spawn(move || {
                        // SAFETY: the thread keeps its apartment until the process ends.
                        let entered = unsafe {
                            windows::Win32::System::Com::CoInitializeEx(
                                None,
                                windows::Win32::System::Com::COINIT_MULTITHREADED,
                            )
                        };
                        ready.send(entered.is_ok()).unwrap();
                        std::thread::sleep(std::time::Duration::from_secs(60));
                    });
                    assert!(wait.recv().unwrap());
                }
                _ => (),
            }
            std::fs::write(file, format!("{:?}", [read(), read()])).unwrap();
            return;
        }
        let folder = tempfile::tempdir().unwrap();
        let counts: Vec<_> = [
            "alone",
            "searched",
            "recent",
            "networks",
            "bluetooth",
            "notices",
            "threads",
            "detached",
        ]
        .into_iter()
        .map(|state| {
            let file = folder.path().join(state);
            let mut command = std::process::Command::new(std::env::current_exe().unwrap());
            command
                .arg("the_list_stays_complete_whatever_happened_before")
                .env(STATE, format!("{state}|{}", file.display()));
            if state == "detached" {
                command
                    .current_dir(folder.path())
                    .env("LOCALAPPDATA", folder.path())
                    .stdin(std::process::Stdio::null())
                    .stdout(std::process::Stdio::null())
                    .stderr(std::process::Stdio::null());
                super::super::process::detach(&mut command);
            }
            command.status().unwrap();
            (state, std::fs::read_to_string(file).unwrap_or_default())
        })
        .collect();
        assert!(
            counts.iter().all(|(_, count)| *count == counts[0].1),
            "{counts:?}"
        );
    }

    /// Set for the copy of this test that runs with another folder for its files.
    const MOVED: &str = "HAPPY_BOT_TEST_MOVED";

    /// The list must be the one Windows itself gives, also for a program whose
    /// own files are elsewhere. Wine has no list of applications.
    #[test]
    fn the_start_menu_lists_applications() {
        if std::env::var_os("WINEPREFIX").is_some() {
            return;
        }
        let _com = com::Apartment::enter();
        let names: Vec<String> = applications()
            .unwrap()
            .into_iter()
            .map(|(n, _)| n)
            .collect();
        let listed = std::process::Command::new("powershell.exe")
            .args(["-NoProfile", "-Command"])
            .arg("[Console]::OutputEncoding = [Text.Encoding]::UTF8; Get-StartApps | Where-Object AppID -NotLike '*://*' | ForEach-Object Name")
            .output()
            .unwrap();
        let listed = String::from_utf8(listed.stdout).unwrap();
        let missing: Vec<&str> = listed
            .lines()
            .filter(|name| !name.is_empty() && !names.iter().any(|n| n == name))
            .collect();
        assert!(
            !names.is_empty() && missing.is_empty(),
            "missing {missing:?} in {names:?}"
        );
        if std::env::var_os(MOVED).is_some() {
            return;
        }
        let elsewhere = tempfile::tempdir().unwrap();
        let output = std::process::Command::new(std::env::current_exe().unwrap())
            .arg("the_start_menu_lists_applications")
            .env("LOCALAPPDATA", elsewhere.path())
            .env(MOVED, "1")
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stdout)
        );
    }
}
