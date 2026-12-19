//! Parse what the Linux device utilities print into typed rows.
//!
//! The daemon's `system_tools` owners run NetworkManager's `nmcli`, util-linux
//! `lsblk`, BlueZ's `bluetoothctl` and CUPS's `lpstat`, then hand the captured
//! text here. Every function is pure: nothing here starts a program, reads a
//! device or changes state, so each parser is tested on synthetic output.
//!
//! The safety rule for drives lives here because it decides which disks may
//! ever be powered off: only USB and card-reader media count as removable,
//! since internal SATA disks also report `hotplug` (Happy Bot KDE
//! `tools/devices.py`). Unknown or malformed input yields no rows rather than
//! guessed ones.
use serde_json::Value;

/// Split one `nmcli --terse` line on unescaped colons and remove the escapes.
pub fn terse(line: &str) -> Vec<String> {
    let mut fields = vec![String::new()];
    let mut chars = line.chars();
    while let Some(c) = chars.next() {
        match c {
            '\\' => {
                if let Some(next) = chars.next() {
                    fields.last_mut().unwrap().push(next)
                }
            }
            ':' => fields.push(String::new()),
            c => fields.last_mut().unwrap().push(c),
        }
    }
    fields
}

#[derive(Debug, PartialEq)]
pub struct Wifi {
    pub in_use: bool,
    pub ssid: String,
    pub signal: String,
    pub security: String,
}
/// Rows of `nmcli -t -f IN-USE,SSID,SIGNAL,SECURITY device wifi list`.
/// Hidden networks have no name and are left out.
pub fn wifi_networks(text: &str) -> Vec<Wifi> {
    text.lines()
        .filter_map(|row| {
            let mut f = terse(row);
            f.resize(4, String::new());
            (!f[1].is_empty()).then(|| Wifi {
                in_use: !f[0].trim().is_empty(),
                ssid: f[1].clone(),
                signal: f[2].clone(),
                security: f[3].clone(),
            })
        })
        .collect()
}

#[derive(Debug, PartialEq)]
pub struct Vpn {
    pub name: String,
    pub kind: String,
    pub active: bool,
}
/// VPN and WireGuard profiles from `nmcli -t -f NAME,TYPE,ACTIVE connection show`.
pub fn vpns(text: &str) -> Vec<Vpn> {
    text.lines()
        .filter_map(|row| {
            let f = terse(row);
            (f.len() == 3 && matches!(f[1].as_str(), "vpn" | "wireguard")).then(|| Vpn {
                name: f[0].clone(),
                kind: f[1].clone(),
                active: f[2] == "yes",
            })
        })
        .collect()
}
/// Names of active Wi-Fi connections in `nmcli -t -f NAME,TYPE connection show --active`.
pub fn active_wifi(text: &str) -> Vec<String> {
    text.lines()
        .map(terse)
        .filter(|f| f.len() == 2 && f[1] == "802-11-wireless")
        .map(|f| f[0].clone())
        .collect()
}

#[derive(Clone, Debug, PartialEq)]
pub struct BlockDevice {
    pub path: String,
    pub label: String,
    pub size: String,
    pub mountpoints: Vec<String>,
    pub removable: bool,
    pub transport: String,
    pub kind: String,
    pub fstype: String,
}
fn flag(v: &Value) -> bool {
    v.as_bool()
        .unwrap_or_else(|| matches!(v.as_str(), Some("1" | "true")) || v.as_u64() == Some(1))
}
fn string(v: &Value) -> String {
    v.as_str().unwrap_or_default().to_owned()
}
/// Flatten `lsblk --json -o NAME,PATH,LABEL,SIZE,MOUNTPOINTS,RM,HOTPLUG,TRAN,TYPE,FSTYPE`.
/// A partition inherits its disk's transport and removability.
pub fn block_devices(json: &Value) -> Vec<BlockDevice> {
    fn walk(devices: &Value, parent: Option<&BlockDevice>, out: &mut Vec<BlockDevice>) {
        for d in devices.as_array().into_iter().flatten() {
            let transport = d["tran"]
                .as_str()
                .filter(|s| !s.is_empty())
                .map(str::to_owned)
                .or_else(|| parent.map(|p| p.transport.clone()))
                .unwrap_or_default();
            let removable = matches!(transport.as_str(), "usb" | "mmc")
                && (flag(&d["rm"]) || flag(&d["hotplug"]) || parent.is_some_and(|p| p.removable));
            let device = BlockDevice {
                path: string(&d["path"]),
                label: string(&d["label"]),
                size: string(&d["size"]),
                mountpoints: d["mountpoints"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(Value::as_str)
                    .filter(|s| !s.is_empty())
                    .map(str::to_owned)
                    .collect(),
                removable,
                transport,
                kind: string(&d["type"]),
                fstype: string(&d["fstype"]),
            };
            out.push(device.clone());
            walk(&d["children"], Some(&device), out);
        }
    }
    let mut out = Vec::new();
    walk(&json["blockdevices"], None, &mut out);
    out
}
/// The whole-disk path of a partition path (`/dev/sdb1` to `/dev/sdb`,
/// `/dev/mmcblk0p1` to `/dev/mmcblk0`).
pub fn disk_of(path: &str) -> &str {
    let trimmed = path.trim_end_matches(|c: char| c.is_ascii_digit());
    trimmed
        .strip_suffix('p')
        .filter(|s| s.ends_with(|c: char| c.is_ascii_digit()))
        .unwrap_or(trimmed)
}

/// `(address, name)` rows of `bluetoothctl devices`.
pub fn bluetooth_devices(text: &str) -> Vec<(String, String)> {
    text.lines()
        .filter_map(|line| {
            let rest = line.strip_prefix("Device ")?;
            let (address, name) = rest.split_once(' ')?;
            let valid = address.len() == 17
                && address.bytes().enumerate().all(|(i, b)| {
                    if i % 3 == 2 {
                        b == b':'
                    } else {
                        b.is_ascii_hexdigit() && !b.is_ascii_lowercase()
                    }
                });
            (valid && !name.trim().is_empty()).then(|| (address.into(), name.trim_end().into()))
        })
        .collect()
}
/// Pairing state and battery percentage from `bluetoothctl info ADDRESS`.
pub fn bluetooth_info(text: &str) -> (Option<bool>, Option<u8>) {
    let value = |key: &str| {
        text.lines()
            .find_map(|l| l.trim().strip_prefix(key)?.trim().into())
    };
    let paired = value("Paired:").and_then(|v: &str| match v {
        "yes" => Some(true),
        "no" => Some(false),
        _ => None,
    });
    let battery = value("Battery Percentage:").and_then(|v: &str| {
        let word = v.split_whitespace().next()?;
        let n = match word.strip_prefix("0x") {
            Some(hex) => u32::from_str_radix(hex, 16).ok()?,
            None => word.parse().ok()?,
        };
        u8::try_from(n).ok().filter(|n| *n <= 100)
    });
    (paired, battery)
}

/// Label the stable columns of `lpstat -l -o`, leaving dates and detail lines intact.
pub fn print_jobs(text: &str) -> String {
    text.lines()
        .map(|line| {
            let mut parts = line.splitn(2, [' ', '\t']);
            let id = parts.next().unwrap_or_default();
            let job = id.rsplit_once('-').is_some_and(|(q, n)| {
                !q.is_empty() && !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit())
            });
            if !job || line.starts_with(char::is_whitespace) {
                return line.to_owned();
            }
            let rest = parts.next().unwrap_or_default();
            let mut words = rest.trim_start_matches([' ', '\t']).splitn(2, [' ', '\t']);
            let owner = words.next().unwrap_or_default();
            let after = words
                .next()
                .unwrap_or_default()
                .trim_start_matches([' ', '\t']);
            let digits = after.bytes().take_while(u8::is_ascii_digit).count();
            let boundary = after[digits..]
                .chars()
                .next()
                .is_none_or(|c| !c.is_alphanumeric() && c != '_');
            if !owner.is_empty() && digits > 0 && boundary {
                format!(
                    "Job ID: {id} | Owner: {owner} | Size: {} bytes{}",
                    &after[..digits],
                    &after[digits..]
                )
            } else {
                format!("Job ID: {id}{}", &line[id.len()..])
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn nmcli_rows_unescape_names() {
        assert_eq!(terse(r"a\:b:c\\d:"), ["a:b", r"c\d", ""]);
        let rows = wifi_networks("*:Home\\:5G:80:WPA2\n :Cafe:40:\n :::\n");
        assert_eq!(rows.len(), 2);
        assert!(rows[0].in_use && rows[0].ssid == "Home:5G" && rows[0].security == "WPA2");
        assert!(!rows[1].in_use && rows[1].security.is_empty());
        let v = vpns("Work:vpn:yes\nHome:802-11-wireless:yes\nTun\\:1:wireguard:no\n");
        assert_eq!(v.len(), 2);
        assert_eq!((v[1].name.as_str(), v[1].active), ("Tun:1", false));
        assert_eq!(active_wifi("Home:802-11-wireless\nlo:loopback\n"), ["Home"]);
    }

    #[test]
    fn only_usb_and_card_media_are_removable() {
        let tree = json!({"blockdevices":[
            {"path":"/dev/sda","tran":"sata","rm":false,"hotplug":true,"type":"disk","children":[
                {"path":"/dev/sda1","tran":null,"rm":false,"hotplug":true,"type":"part","fstype":"ext4","mountpoints":["/srv"]}]},
            {"path":"/dev/sdb","tran":"usb","rm":"1","hotplug":"0","type":"disk","children":[
                {"path":"/dev/sdb1","tran":null,"rm":false,"type":"part","fstype":"vfat","label":"STICK","mountpoints":[null]}]},
            {"path":"/dev/mmcblk0","tran":"mmc","rm":false,"hotplug":true,"type":"disk"}]});
        let d = block_devices(&tree);
        let removable: Vec<_> = d
            .iter()
            .filter(|d| d.removable)
            .map(|d| d.path.as_str())
            .collect();
        assert_eq!(removable, ["/dev/sdb", "/dev/sdb1", "/dev/mmcblk0"]);
        assert_eq!(d[1].transport, "sata");
        assert!(d[3].mountpoints.is_empty());
        assert_eq!(disk_of("/dev/sdb1"), "/dev/sdb");
        assert_eq!(disk_of("/dev/mmcblk0p1"), "/dev/mmcblk0");
        assert_eq!(disk_of("/dev/nvme0n1p2"), "/dev/nvme0n1");
        assert_eq!(disk_of("/dev/sdb"), "/dev/sdb");
    }

    #[test]
    fn bluetooth_rows_and_details() {
        let rows = bluetooth_devices(
            "Device AA:BB:CC:DD:EE:FF Ear Buds\nDevice aa:bb:cc:dd:ee:ff lower\nController x\n",
        );
        assert_eq!(rows, [("AA:BB:CC:DD:EE:FF".into(), "Ear Buds".into())]);
        assert_eq!(
            bluetooth_info("\tPaired: yes\n\tBattery Percentage: 0x50 (80)\n"),
            (Some(true), Some(80))
        );
        assert_eq!(
            bluetooth_info("\tPaired: no\n\tBattery Percentage: 140\n"),
            (Some(false), None)
        );
    }

    #[test]
    fn print_job_columns_are_labelled() {
        let text = "Office-12  ken  2048  Mon 01 Jan\n\tStatus: waiting\nLaser-3\n";
        assert_eq!(
            print_jobs(text),
            "Job ID: Office-12 | Owner: ken | Size: 2048 bytes  Mon 01 Jan\n\tStatus: waiting\nJob ID: Laser-3"
        );
    }
}
