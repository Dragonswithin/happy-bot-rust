//! Linux user identity, session paths and installed desktop integrations.
use super::*;
use nix::unistd::{Gid, Group, Uid, User};
use std::os::unix::fs::PermissionsExt;

pub fn uid() -> u32 {
    Uid::current().as_raw()
}
pub fn runtime_root() -> PathBuf {
    env::var_os("XDG_RUNTIME_DIR")
        .filter(|s| !s.is_empty())
        .map(|s| PathBuf::from(s).join("happy-bot"))
        .unwrap_or_else(|| PathBuf::from(format!("/tmp/happy-bot-{}", uid())))
}
pub fn default_port() -> Result<u16, String> {
    u16::try_from(u64::from(uid().saturating_sub(1000)) + 19000)
        .map_err(|_| "UID-derived port exceeds 65535; set HAPPY_BOT_DAEMON_PORT".into())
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
pub fn broker() -> Value {
    let path = env::var("HAPPY_BOT_ROOT_BROKER").unwrap_or_default();
    let group = env::var("HAPPY_BOT_ADMIN_GROUP").unwrap_or_default();
    let member = Group::from_name(group.trim())
        .ok()
        .flatten()
        .is_some_and(|g| g.gid == Gid::current() || g.mem.contains(&username()));
    json!({"available":!path.trim().is_empty() && Path::new(path.trim()).exists(), "path":path.trim(), "group":group.trim(), "admin_group":member})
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
            Capability::WindowControl => &["kwin_wayland", "kwin_x11"],
            Capability::DesktopSettings => &["kwriteconfig6", "wpctl"],
            Capability::Notifications => &["notify-send"],
            Capability::Clipboard => &["wl-paste", "xclip"],
            Capability::FileSearch => &["baloosearch6", "plocate"],
            Capability::Packages => &["apt", "dnf", "zypper", "pacman", "flatpak"],
            Capability::SessionService => &["systemctl"],
            Capability::PhoneLink => &["kdeconnect-cli"],
        };
        names.iter().copied().find(|s| installed(s))
    }
    fn folders(&self, overrides: &Value) -> Value {
        let home = home();
        let dirs = fs::read_to_string(config_root().join("user-dirs.dirs")).unwrap_or_default();
        let mut result = json!({});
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
            result[name] = overrides.get(name).cloned().unwrap_or(json!(path));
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
