//! Linux adapter for the session daemon and status client.
//!
//! Resolve UID, user groups, XDG user folders, executable and Flatpak terminal candidates,
//! application names and icons for window classes (`apps`),
//! and the local calendar month's usage ledger. Each discovery read reflects the current
//! session. Missing integrations and inaccessible spending records are handled separately.
//! The UID-derived port is checked for overflow and a broker presence check grants no authority.
//! `applications` reads the desktop-entry catalogue the assistant's application tools use;
//! `quick` reads the narrower launcher catalogue for search.
//! `devices` parses device utility output for the daemon's system tools without running them.
//! `disk`, `process` and `session` have counterparts with the same functions on Windows.
pub mod applications;
pub mod apps;
pub mod devices;
pub mod disk;
pub mod files;
pub mod locations;
pub mod process;
pub mod quick;
mod session;
use super::*;
use happy_bot_core::{Broker, MonthlyCosts, read_regular};
use nix::unistd::{Gid, Group, Uid, User};
pub use session::SessionDir;
use std::io;
use std::os::unix::fs::PermissionsExt;

pub fn uid() -> u32 {
    Uid::current().as_raw()
}
pub fn config_root() -> PathBuf {
    xdg("XDG_CONFIG_HOME", &home().join(".config"))
}
/// Happy Bot's own settings folder.
pub fn settings_dir() -> PathBuf {
    config_root().join("happy-bot")
}
pub fn data_root() -> PathBuf {
    xdg("XDG_DATA_HOME", &home().join(".local/share")).join("happy-bot")
}
/// The folder of the lock that an update takes before it replaces programs.
/// A manual run without a user manager has no live installer and no folder.
pub fn update_lock_dir() -> Option<PathBuf> {
    env::var_os("XDG_RUNTIME_DIR")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
}
pub fn runtime_root() -> PathBuf {
    update_lock_dir()
        .map(|p| p.join("happy-bot"))
        .unwrap_or_else(|| PathBuf::from(format!("/tmp/happy-bot-{}", uid())))
}
pub fn default_port() -> u16 {
    port_for_uid(uid())
}
pub fn username() -> String {
    ["LOGNAME", "USER", "LNAME", "USERNAME"]
        .iter()
        .find_map(|k| env::var(k).ok().filter(|s| !s.is_empty()))
        .or_else(|| {
            User::from_uid(Uid::current())
                .ok()
                .flatten()
                .map(|u| u.name)
        })
        .unwrap_or_default()
}
pub fn broker() -> Broker {
    let path = env::var("HAPPY_BOT_ROOT_BROKER").unwrap_or_default();
    let group = env::var("HAPPY_BOT_ADMIN_GROUP").unwrap_or_default();
    let member = Group::from_name(group.trim())
        .ok()
        .flatten()
        .is_some_and(|g| g.gid == Gid::current() || g.mem.contains(&username()));
    Broker {
        available: !path.trim().is_empty() && Path::new(path.trim()).exists(),
        path: path.trim().into(),
        group: group.trim().into(),
        admin_group: member,
    }
}
fn installed(name: &str) -> bool {
    env::split_paths(&env::var_os("PATH").unwrap_or_default()).any(|dir| {
        dir.join(name)
            .metadata()
            .is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
    })
}
pub struct Native;
impl DesktopPlatform for Native {
    fn installed_backend(&self, cap: Capability) -> Option<&'static str> {
        let names: &[&str] = match cap {
            Capability::WindowControl => &["kwin_wayland"],
            Capability::DesktopSettings => &["kwriteconfig6", "wpctl"],
            Capability::Notifications => &["notify-send"],
            Capability::Clipboard => &["wl-paste"],
            Capability::FileSearch => &["baloosearch6", "plocate"],
            Capability::Packages => &["apt", "dnf", "zypper", "pacman", "flatpak"],
            Capability::SessionService => &["systemctl"],
            Capability::PhoneLink => &["kdeconnect-cli"],
        };
        names.iter().copied().find(|s| installed(s))
    }
    fn folders(&self, overrides: &BTreeMap<String, String>) -> BTreeMap<String, String> {
        let home = home();
        let dirs = read_regular(&config_root().join("user-dirs.dirs"), 256 * 1024)
            .ok()
            .and_then(|bytes| String::from_utf8(bytes).ok())
            .unwrap_or_default();
        let mut result = BTreeMap::new();
        for (name, key) in [
            ("Desktop", "DESKTOP"),
            ("Documents", "DOCUMENTS"),
            ("Downloads", "DOWNLOAD"),
            ("Pictures", "PICTURES"),
            ("Music", "MUSIC"),
            ("Videos", "VIDEOS"),
        ] {
            let prefix = format!("XDG_{key}_DIR=");
            let path = dirs
                .lines()
                .rev()
                .find_map(|l| l.trim().strip_prefix(&prefix).filter(|v| !v.is_empty()))
                .map(|v| {
                    v.trim_matches('"')
                        .replace("$HOME", &home.to_string_lossy())
                })
                .unwrap_or_else(|| home.join(name).display().to_string());
            result.insert(name.into(), overrides.get(name).cloned().unwrap_or(path));
        }
        result
    }
    fn terminals(&self) -> Vec<&'static str> {
        [
            "konsole",
            "kwi",
            "kitty",
            "alacritty",
            "foot",
            "wezterm",
            "kgx",
            "gnome-terminal",
            "xterm",
        ]
        .into_iter()
        .filter(|n| {
            if installed(n) {
                return true;
            }
            if !matches!(*n, "kwi" | "konsole") {
                return false;
            }
            let app = format!("org.kde.{n}");
            installed(&app)
                || [
                    home().join(".local/share/flatpak/exports/bin"),
                    PathBuf::from("/var/lib/flatpak/exports/bin"),
                ]
                .iter()
                .any(|p| p.join(&app).is_file())
        })
        .collect()
    }
}

pub fn local_month() -> Option<String> {
    let mut calendar = std::mem::MaybeUninit::uninit();
    // SAFETY: time accepts a null output, and localtime_r initializes the caller's
    // tm on success. Both pointers remain valid for the duration of the call.
    let local = unsafe {
        let now = nix::libc::time(std::ptr::null_mut());
        if nix::libc::localtime_r(&now, calendar.as_mut_ptr()).is_null() {
            return None;
        }
        calendar.assume_init()
    };
    Some(format!(
        "{:04}-{:02}",
        local.tm_year + 1900,
        local.tm_mon + 1
    ))
}
pub fn monthly_costs() -> MonthlyCosts {
    let (Some(month), Ok(path)) = (local_month(), accounting_path()) else {
        return MonthlyCosts::unavailable();
    };
    match read_regular(&path, 16 * 1024 * 1024) {
        Ok(bytes) => MonthlyCosts::read(&bytes, &month),
        Err(e) if e.kind() == io::ErrorKind::NotFound && !path.is_symlink() => {
            MonthlyCosts::empty()
        }
        Err(_) => MonthlyCosts::unavailable(),
    }
}
