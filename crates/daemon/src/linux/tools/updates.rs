//! Pending updates, update history, firmware and Flatpak permissions. Port of the KDE
//! reference's `tools/software.py` (everything but the search).
//!
//! `check_updates` lists what is waiting without changing anything: distribution packages
//! (`checkupdates`, which syncs a private copy of the lists), the AUR (`yay -Qua`, only on
//! Arch-based systems) and Flatpak apps (`flatpak remote-ls --updates`). Each source is checked
//! independently and one that could not answer is named, never counted as "nothing to update".
//! It also says whether the kernel is among them or a restart is already pending. The optional
//! update command is text for `run_in_terminal`, never run here.
//!
//! `recent_updates` reads `/var/log/pacman.log`; `firmware_updates` reads `fwupdmgr get-updates
//! --json`. `flatpak_permissions` reads `flatpak info --show-permissions`;
//! `set_flatpak_permission` (catalogue risk `change`) applies exactly one validated
//! `flatpak override --user` option for this user only. Programs run through `host`.
use super::{Fault, Result, Value, host};
use regex::Regex;
use std::{path::Path, sync::LazyLock};

pub(super) const NAMES: &[&str] = &[
    "check_updates",
    "recent_updates",
    "firmware_updates",
    "flatpak_permissions",
    "set_flatpak_permission",
];
const PACMAN_LOG: &str = "/var/log/pacman.log";
const LIST_LIMIT: usize = 25;
static KERNEL: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^linux(-[a-z]+)?$").unwrap());
static APP: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^[A-Za-z0-9_.-]{3,120}$").unwrap());
static PERMISSION: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"^(--(?:no)?filesystem=[^\s;]+|--(?:un)?share=(?:network|ipc)|--(?:no)?socket=[a-z-]+|--(?:no)?device=[a-z]+|--reset)$",
    )
    .unwrap()
});

/// Lines listing updates, empty for none, or None when the source could not be checked.
async fn waiting(args: &[&str], none_code: Option<i32>, seconds: u64) -> Option<Vec<String>> {
    if !host::installed(args[0]) {
        return None;
    }
    let out = host::run(args, seconds).await;
    if out.ok {
        return Some(
            out.stdout
                .lines()
                .map(str::trim)
                .filter(|l| !l.is_empty())
                .map(String::from)
                .collect(),
        );
    }
    (none_code.is_some() && out.code == none_code && out.stdout.trim().is_empty()).then(Vec::new)
}

/// Why a reboot is needed now, or "" when nothing says so.
fn pending_reboot() -> String {
    if Path::new("/run/reboot-required").exists() {
        return "the system reports that a reboot is required".into();
    }
    let release = std::fs::read_to_string("/proc/sys/kernel/osrelease").unwrap_or_default();
    let release = release.trim();
    let modules = Path::new("/usr/lib/modules");
    if release.is_empty() || modules.join(release).is_dir() {
        return String::new();
    }
    // Containers share the host's kernel; minimal systems may have no modules at all.
    let container = std::env::var_os("container").is_some()
        || [
            "/.dockerenv",
            "/run/.containerenv",
            "/run/systemd/container",
            "/run/host/container-manager",
        ]
        .iter()
        .any(|m| Path::new(m).exists());
    if container {
        return String::new();
    }
    let replaced = std::fs::read_dir(modules)
        .into_iter()
        .flatten()
        .flatten()
        .any(|e| e.path().join("modules.dep").is_file());
    if replaced {
        format!("the running kernel ({release}) was replaced by an update")
    } else {
        String::new()
    }
}

async fn check_updates(args: &Value) -> Result<String> {
    let commands: [(&str, &[&str], Option<i32>, u64); 3] = [
        ("distribution", &["checkupdates"], Some(2), 180),
        ("AUR", &["yay", "-Qua"], Some(1), 180),
        (
            "Flatpak",
            &[
                "flatpak",
                "remote-ls",
                "--updates",
                "--columns=application,version",
            ],
            None,
            120,
        ),
    ];
    let source = args["source"].as_str().unwrap_or("all");
    if source != "all" && !commands.iter().any(|c| c.0 == source) {
        return Err(Fault::failed("Choose all, distribution, AUR or Flatpak."));
    }
    if source == "all" && !commands.iter().any(|c| host::installed(c.1[0])) {
        return Ok("This computer's updates are not checked here. Open Discover's Updates page with the command \
                   plasma-discover --mode update."
            .into());
    }
    // The AUR exists only on Arch-based systems; elsewhere it is not a source that failed.
    let arch = ["pacman", "checkupdates", "yay"]
        .iter()
        .any(|p| host::installed(p));
    let mut sources: Vec<(&str, Option<Vec<String>>)> = Vec::new();
    for (name, command, none, seconds) in commands {
        if source == name || source == "all" && (name != "AUR" || arch) {
            sources.push((name, waiting(command, none, seconds).await));
        }
    }
    let failed: Vec<&str> = sources
        .iter()
        .filter(|s| s.1.is_none())
        .map(|s| s.0)
        .collect();
    let found: Vec<(&str, &Vec<String>)> = sources
        .iter()
        .filter_map(|(n, l)| l.as_ref().filter(|l| !l.is_empty()).map(|l| (*n, l)))
        .collect();
    let total: usize = found.iter().map(|f| f.1.len()).sum();
    let mut report = vec![format!(
        "{total} update{} waiting{}",
        if total == 1 { "" } else { "s" },
        if found.is_empty() {
            ".".into()
        } else {
            format!(
                ": {}",
                found
                    .iter()
                    .map(|(n, l)| format!("{} from {n}", l.len()))
                    .collect::<Vec<_>>()
                    .join(", ")
            )
        }
    )];
    for (name, lines) in &found {
        report.push(format!("{name}:"));
        report.extend(lines.iter().take(LIST_LIMIT).map(|l| format!("  {l}")));
        if lines.len() > LIST_LIMIT {
            report.push(format!("  … and {} more", lines.len() - LIST_LIMIT));
        }
    }
    if !failed.is_empty() {
        report.push(format!(
            "Could not check: {} (offline, or the source is not set up).",
            failed.join(", ")
        ));
    }
    let distribution = found.iter().find(|f| f.0 == "distribution");
    if distribution.is_some_and(|(_, lines)| {
        lines
            .iter()
            .any(|l| KERNEL.is_match(l.split_whitespace().next().unwrap_or_default()))
    }) {
        report.push("The kernel is among them: a restart will be needed afterwards.".into());
    }
    let reboot = pending_reboot();
    if !reboot.is_empty() {
        report.push(format!("A restart is already needed: {reboot}."));
    }
    if args["include_update_command"] != true || source != "all" {
        return Ok(report.join("\n"));
    }
    let mut steps = Vec::new();
    if found.iter().any(|f| matches!(f.0, "distribution" | "AUR")) {
        steps.push(if host::installed("yay") {
            "yay -Syu"
        } else {
            "sudo pacman -Syu"
        });
    }
    if found.iter().any(|f| f.0 == "Flatpak") {
        steps.push("flatpak update -y");
    }
    if !steps.is_empty() {
        report.push(format!(
            "To update everything, run in a terminal (it asks for the password): {}",
            steps.join(" && ")
        ));
    }
    Ok(report.join("\n"))
}

/// The package history in `log` (pacman's format), filtered by `wanted`.
fn history(log: &str, wanted: &str) -> String {
    static ACTIONS: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
            r"^\[([^\]]+)\] \[ALPM\] (installed|upgraded|removed|downgraded) (\S+) \((.*)\)$",
        )
        .unwrap()
    });
    let wanted = wanted.to_lowercase();
    let lines: Vec<&str> = log.lines().collect();
    let start = lines.len().saturating_sub(20_000);
    let changes: Vec<[&str; 4]> = lines[start..]
        .iter()
        .filter_map(|l| ACTIONS.captures(l))
        .map(|c| std::array::from_fn(|i| c.get(i + 1).map_or("", |m| m.as_str())))
        .filter(|c: &[&str; 4]| wanted.is_empty() || c[2].to_lowercase().contains(&wanted))
        .collect();
    let Some(last) = changes.last() else {
        return format!(
            "No package changes are recorded{}",
            if wanted.is_empty() {
                ".".into()
            } else {
                format!(" for {wanted}.")
            }
        );
    };
    let day: String = last[0].chars().take(10).collect();
    let shown: Vec<&[&str; 4]> = if wanted.is_empty() {
        changes.iter().filter(|c| c[0].starts_with(&day)).collect()
    } else {
        changes[changes.len().saturating_sub(40)..].iter().collect()
    };
    let mut counts: Vec<(&str, usize)> = Vec::new();
    for change in &shown {
        match counts.iter_mut().find(|(a, _)| *a == change[1]) {
            Some(entry) => entry.1 += 1,
            None => counts.push((change[1], 1)),
        }
    }
    let summary = counts
        .iter()
        .map(|(a, n)| format!("{n} {a}"))
        .collect::<Vec<_>>()
        .join(", ");
    let body = shown[shown.len().saturating_sub(80)..]
        .iter()
        .map(|[time, action, name, detail]| {
            format!(
                "{}  {action:<10} {name} ({detail})",
                time.chars().take(16).collect::<String>()
            )
        })
        .collect::<Vec<_>>()
        .join("\n");
    let kernel = shown.iter().any(|c| KERNEL.is_match(c[2]));
    format!(
        "{}: {summary}\n{body}{}",
        if wanted.is_empty() {
            format!("Latest update day {day}")
        } else {
            format!("Changes to {wanted}")
        },
        if kernel {
            "\nThe kernel was updated: a reboot is needed to use it."
        } else {
            ""
        }
    )
}

/// Each device with offered firmware, from `fwupdmgr get-updates --json`.
fn firmware(json: &str) -> Option<String> {
    let doc: Value = serde_json::from_str(json).ok()?;
    let mut records = Vec::new();
    for device in doc.get("Devices")?.as_array()? {
        let device = device.as_object()?;
        let releases = match device.get("Releases") {
            None => continue,
            Some(r) => r.as_array()?,
        };
        if releases.is_empty() {
            continue;
        }
        let text = |v: Option<&Value>| {
            v.and_then(Value::as_str)
                .filter(|s| !s.is_empty())
                .unwrap_or("unknown")
                .to_owned()
        };
        let versions = releases
            .iter()
            .map(|r| r.as_object().map(|r| text(r.get("Version"))))
            .collect::<Option<Vec<_>>>()?
            .join(", ");
        let mut fields = vec![
            format!("Device name: {}", text(device.get("Name"))),
            format!("Installed version: {}", text(device.get("Version"))),
            format!("Available firmware: {versions}"),
        ];
        if device
            .get("Flags")
            .and_then(Value::as_array)
            .is_some_and(|f| f.iter().any(|v| v == "require-ac"))
        {
            fields.push("Requires external AC power.".into());
        }
        records.push(fields.join("\n"));
    }
    Some(if records.is_empty() {
        "No firmware updates are available.".into()
    } else {
        records.join("\n\n")
    })
}

async fn firmware_updates() -> String {
    if !host::installed("fwupdmgr") {
        return "Could not check firmware updates: fwupdmgr is unavailable.".into();
    }
    let out = host::run(&["fwupdmgr", "get-updates", "--json"], 120).await;
    if out.code == Some(2) {
        return "No firmware updates are available.".into();
    }
    if !out.ok {
        let why = out.stderr.trim();
        return format!(
            "Could not check firmware updates: {}",
            if why.is_empty() {
                "fwupdmgr failed."
            } else {
                why
            }
        );
    }
    firmware(&out.stdout)
        .unwrap_or_else(|| "Could not read firmware update information from fwupdmgr.".into())
}

pub(super) async fn run(name: &str, args: &Value) -> Result<String> {
    let app = args["app"].as_str().unwrap_or_default().trim();
    match name {
        "check_updates" => check_updates(args).await,
        "recent_updates" => {
            let log = super::super::api::blocking(|| {
                std::fs::read(PACMAN_LOG)
                    .map(|b| String::from_utf8_lossy(&b).into_owned())
                    .map_err(|e| Fault::failed(format!("the package log could not be read: {e}")))
            })
            .await?;
            Ok(history(&log, args["package"].as_str().unwrap_or_default()))
        }
        "firmware_updates" => Ok(firmware_updates().await),
        "flatpak_permissions" => {
            if !APP.is_match(app) {
                return Err(Fault::failed(
                    "'app' must be a Flatpak application id such as org.mozilla.firefox",
                ));
            }
            let out = host::checked(&["flatpak", "info", "--show-permissions", app], 20).await?;
            Ok(if out.is_empty() {
                "No special permissions.".into()
            } else {
                out
            })
        }
        "set_flatpak_permission" => {
            let permission = args["permission"].as_str().unwrap_or_default().trim();
            if !APP.is_match(app) {
                return Err(Fault::failed("'app' must be a Flatpak application id"));
            }
            if !PERMISSION.is_match(permission) {
                return Err(Fault::failed(
                    "'permission' must be one flatpak override option such as --filesystem=~/Music, \
                     --nofilesystem=home, --unshare=network, --socket=wayland, --device=dri or --reset",
                ));
            }
            host::checked(&["flatpak", "override", "--user", permission, app], 20).await?;
            Ok(format!(
                "Applied {permission} to {app} for this user. Restart the app for it to take effect."
            ))
        }
        _ => Err(Fault::invalid("That tool is unavailable.")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pacman_history_reports_the_last_day_and_kernel() {
        let log = "[2026-12-01T10:00:00+0100] [ALPM] installed kate (24.1-1)\n\
                   [2026-12-02T09:30:00+0100] [ALPM] upgraded linux (6.1-1 -> 6.2-1)\n\
                   [2026-12-02T09:31:00+0100] [ALPM] upgraded kate (24.1-1 -> 24.2-1)\n\
                   [2026-12-02T09:31:00+0100] [ALPM-SCRIPTLET] noise\n";
        assert_eq!(
            history(log, ""),
            "Latest update day 2026-12-02: 2 upgraded\n\
             2026-12-02T09:30  upgraded   linux (6.1-1 -> 6.2-1)\n\
             2026-12-02T09:31  upgraded   kate (24.1-1 -> 24.2-1)\n\
             The kernel was updated: a reboot is needed to use it."
        );
        assert!(history(log, "KATE").starts_with("Changes to kate: 1 installed, 1 upgraded\n"));
        assert_eq!(
            history(log, "none"),
            "No package changes are recorded for none."
        );
    }

    #[test]
    fn firmware_lists_offered_releases() {
        let json = r#"{"Devices":[{"Name":"Dock","Version":"1.0","Flags":["require-ac"],
            "Releases":[{"Version":"1.2"},{}]},{"Name":"Pad","Releases":[]}]}"#;
        assert_eq!(
            firmware(json).unwrap(),
            "Device name: Dock\nInstalled version: 1.0\nAvailable firmware: 1.2, unknown\n\
             Requires external AC power."
        );
        assert!(firmware(r#"{"Devices":{}}"#).is_none());
        assert!(PERMISSION.is_match("--filesystem=~/Music"));
        assert!(!PERMISSION.is_match("--filesystem=/a;rm"));
    }
}
