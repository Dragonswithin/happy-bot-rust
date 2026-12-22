//! Removable drives and temperatures, ported from Happy Bot KDE
//! `tools/devices.py`.
//!
//! Drives are listed with `lsblk --json`, flattened and classified by
//! `happy_bot_platform::devices::block_devices`: only USB and card-reader
//! media are removable. `drive_action` mounts, unmounts or ejects one of
//! those as the user through `udisksctl` and polkit, never a disk with any
//! partition mounted outside the desktop's media folders, and re-reads
//! `lsblk` to confirm the mount state. Root access is never requested here.
//!
//! `temperatures` reports the daemon's own sensor sampling (`system`
//! monitor, with the user's thresholds and modes) once it has a sample,
//! and otherwise summarises `sensors -j` per chip as the reference does.
use super::{Fault, Result, Value, checked, displays::general};
use crate::session::{Session, system};
use happy_bot_platform::devices::{self, BlockDevice};

pub(super) const NAMES: &[&str] = &["list_drives", "drive_action", "temperatures"];
const USER_MEDIA: &[&str] = &["/run/media/", "/media/"];

async fn block() -> Result<Vec<BlockDevice>> {
    let text = checked(
        "lsblk",
        &[
            "--json",
            "-o",
            "NAME,PATH,LABEL,SIZE,MOUNTPOINTS,RM,HOTPLUG,TRAN,TYPE,FSTYPE",
        ],
        20,
    )
    .await?;
    let json: Value = serde_json::from_str(&text)
        .map_err(|_| Fault::failed("lsblk did not return a drive list."))?;
    Ok(devices::block_devices(&json))
}
fn listing(all: &[BlockDevice]) -> String {
    let lines: Vec<String> = all
        .iter()
        .filter(|d| {
            matches!(d.kind.as_str(), "part" | "disk" | "crypt")
                && (!d.fstype.is_empty() || d.kind == "disk")
        })
        .map(|d| {
            let state = if !d.mountpoints.is_empty() {
                format!("mounted at {}", d.mountpoints.join(", "))
            } else if !d.fstype.is_empty() {
                "not mounted".into()
            } else {
                String::new()
            };
            format!(
                "{}  {}  {}  {}  transport: {}  {state}",
                d.path,
                d.label,
                d.size,
                if d.removable { "removable" } else { "internal" },
                if d.transport.is_empty() {
                    "unknown"
                } else {
                    &d.transport
                }
            )
        })
        .collect();
    if lines.is_empty() {
        "No drives found.".into()
    } else {
        lines.join("\n")
    }
}
/// The removable drive `target` names, refusing any that belongs to the
/// system's own setup.
fn removable(all: &[BlockDevice], target: &str) -> Result<BlockDevice> {
    let device = all
        .iter()
        .find(|d| d.path == target || !d.label.is_empty() && d.label == target)
        .ok_or_else(|| Fault::missing(format!("No drive {target}. {}", listing(all))))?;
    if !device.removable {
        return Err(Fault::denied(format!(
            "{target} is an internal drive; only removable drives are handled here."
        )));
    }
    let disk = devices::disk_of(&device.path);
    let fixed: Vec<&str> = all
        .iter()
        .filter(|d| d.path.starts_with(disk))
        .flat_map(|d| &d.mountpoints)
        .map(String::as_str)
        .filter(|m| !USER_MEDIA.iter().any(|r| m.starts_with(r)))
        .collect();
    if !fixed.is_empty() {
        return Err(Fault::denied(format!(
            "{target} is mounted as part of the system's setup ({}), so it is not unmounted or ejected here; the user can do it in a terminal if they mean to.",
            fixed.join(", ")
        )));
    }
    Ok(device.clone())
}
fn mounted(all: &[BlockDevice], prefix: &str) -> bool {
    all.iter()
        .any(|d| d.path.starts_with(prefix) && !d.mountpoints.is_empty())
}
async fn action(args: &Value) -> Result<String> {
    let action = args["action"].as_str().unwrap_or_default();
    if !matches!(action, "mount" | "unmount" | "eject") {
        return Err(Fault::invalid("'action' must be mount, unmount or eject."));
    }
    let target = args["drive"].as_str().unwrap_or_default().trim();
    let all = block().await?;
    let device = removable(&all, target)?;
    let path = device.path.as_str();
    if action != "eject" {
        let said = checked("udisksctl", &[action, "-b", path], 60).await?;
        let now = block().await?;
        let on = now
            .iter()
            .any(|d| d.path == path && !d.mountpoints.is_empty());
        if on != (action == "mount") {
            return Err(Fault::failed(format!(
                "udisksctl answered, but {path} is {}.",
                if on { "still mounted" } else { "not mounted" }
            )));
        }
        return Ok(said);
    }
    for child in all.iter().filter(|d| d.path.starts_with(path)) {
        if !child.mountpoints.is_empty() {
            checked("udisksctl", &["unmount", "-b", &child.path], 60).await?;
        }
    }
    let disk = if device.kind == "part" {
        devices::disk_of(path)
    } else {
        path
    };
    checked("udisksctl", &["power-off", "-b", disk], 60).await?;
    if mounted(&block().await?, disk) {
        return Err(Fault::failed(format!(
            "udisksctl answered, but part of {disk} is still mounted."
        )));
    }
    Ok(format!(
        "{} can be unplugged now.",
        if device.label.is_empty() {
            path
        } else {
            &device.label
        }
    ))
}

/// The daemon's sampled sensors with their thresholds (reference `monitored_temperatures`).
fn monitored(health: &Value) -> String {
    let mut rows = vec![];
    for s in health["sensors"].as_array().into_iter().flatten() {
        if s["unit"] != "°C" {
            continue;
        }
        let label = format!(
            "{} / {}",
            s["device"].as_str().unwrap_or_default(),
            s["display_name"].as_str().unwrap_or_default()
        );
        if s["mode"] == "ignore" {
            rows.push(format!("{label}: ignored"));
            continue;
        }
        let mut details = vec![match s["value"].as_f64() {
            Some(v) => format!("current {}°C", general(v, 6)),
            None => "current reading unavailable".into(),
        }];
        for (key, title) in [
            ("low", "low"),
            ("high", "warning"),
            ("critical", "critical"),
        ] {
            if let Some(v) = s[key].as_f64() {
                details.push(format!("{title} threshold {}°C", general(v, 6)))
            }
        }
        if s["high"].is_null() {
            details.push("no warning threshold configured".into())
        }
        if s["mode"] == "recommended"
            && let Some(v) = s["advisory_high"].as_f64()
        {
            details.push(format!(
                "advisory after one minute above {}°C",
                general(v, 6)
            ))
        }
        if s["label"]
            .as_str()
            .is_some_and(|l| l.eq_ignore_ascii_case("tctl"))
        {
            details.push("cooling control value, do not compare directly with die Tjmax".into())
        }
        rows.push(format!("{label}: {}", details.join(", ")))
    }
    if rows.is_empty() {
        "No temperature sensors were found.".into()
    } else {
        rows.join("\n")
    }
}
/// Per-chip readings of `sensors -j` (reference `temperatures`).
fn chips(data: &Value) -> String {
    let mut lines = vec![];
    for (chip, readings) in data.as_object().into_iter().flatten() {
        let mut values = vec![];
        for (label, entry) in readings.as_object().into_iter().flatten() {
            for (key, value) in entry.as_object().into_iter().flatten() {
                if key.starts_with("temp")
                    && key.ends_with("_input")
                    && let Some(v) = value.as_f64().filter(|v| *v != 0.)
                {
                    values.push(format!("{label} {v:.0}°C"))
                }
            }
        }
        if !values.is_empty() {
            lines.push(format!(
                "{}: {}",
                chip.split('-').next().unwrap_or_default(),
                values.join(", ")
            ))
        }
    }
    if lines.is_empty() {
        "No temperature sensors were found.".into()
    } else {
        lines.join("\n")
    }
}
async fn temperatures(s: &Session) -> Result<String> {
    let health = system::health(s);
    if health["sampled"] == true {
        return Ok(monitored(&health));
    }
    let text = checked("sensors", &["-j"], 20).await?;
    let data: Value = if text.trim().is_empty() {
        Value::Object(Default::default())
    } else {
        serde_json::from_str(&text).map_err(|_| Fault::failed("sensors did not return JSON."))?
    };
    Ok(chips(&data))
}

pub(super) async fn run(s: &Session, name: &str, args: &Value) -> Result<String> {
    match name {
        "list_drives" => Ok(listing(&block().await?)),
        "drive_action" => action(args).await,
        _ => temperatures(s).await,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn drives_and_sensors() {
        let all = devices::block_devices(&json!({"blockdevices":[
            {"path":"/dev/sda","tran":"sata","size":"1T","type":"disk","hotplug":true,"children":[
                {"path":"/dev/sda1","type":"part","fstype":"ext4","size":"1T","mountpoints":["/"]}]},
            {"path":"/dev/sdb","tran":"usb","rm":true,"size":"16G","type":"disk","children":[
                {"path":"/dev/sdb1","type":"part","fstype":"vfat","label":"STICK","size":"16G","mountpoints":["/run/media/u/STICK"]}]},
            {"path":"/dev/sdc","tran":"usb","rm":true,"size":"2T","type":"disk","children":[
                {"path":"/dev/sdc1","type":"part","fstype":"ext4","size":"2T","mountpoints":["/srv/data"]}]}]}));
        assert!(listing(&all).contains(
            "/dev/sdb1  STICK  16G  removable  transport: usb  mounted at /run/media/u/STICK"
        ));
        assert_eq!(removable(&all, "STICK").unwrap().path, "/dev/sdb1");
        assert!(
            removable(&all, "/dev/sda1")
                .unwrap_err()
                .message
                .contains("internal")
        );
        assert!(
            removable(&all, "/dev/sdc1")
                .unwrap_err()
                .message
                .contains("/srv/data")
        );
        assert!(removable(&all, "/dev/zz").is_err());
        let health = json!({"sampled":true,"sensors":[
            {"unit":"°C","device":"k10temp","display_name":"CPU","label":"Tctl","mode":"recommended","value":51.5,"low":null,"high":90,"critical":100,"advisory_high":70},
            {"unit":"°C","device":"nvme","display_name":"SSD","label":"Composite","mode":"ignore"},
            {"unit":"RPM","device":"fan"}]});
        assert_eq!(
            monitored(&health),
            "k10temp / CPU: current 51.5°C, warning threshold 90°C, critical threshold 100°C, advisory after one minute above 70°C, cooling control value, do not compare directly with die Tjmax\nnvme / SSD: ignored"
        );
        assert_eq!(
            chips(
                &json!({"k10temp-pci-00c3":{"Adapter":"PCI","Tctl":{"temp1_input":51.4}},"fan-x":{"f":{"fan1_input":900}}})
            ),
            "k10temp: Tctl 51°C"
        );
    }
}
