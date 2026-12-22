//! Read UDisks without interactive authorization. SMART access for an
//! individual drive is a separate, explicit UI operation through systemd.
use super::{
    Session,
    api::{Fault, Input, Result},
    name, number, paths, platform, process, store, text,
};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, HashSet},
    fs,
    os::unix::fs::{FileTypeExt, MetadataExt},
    path::{Path, PathBuf},
    time::{Duration, SystemTime},
};

const SERVICE: &str = "org.freedesktop.UDisks2";
const DRIVE: &str = "org.freedesktop.UDisks2.Drive";
const CTRL: &str = "org.freedesktop.UDisks2.NVMe.Controller";
const BLOCK: &str = "org.freedesktop.UDisks2.Block";
async fn bus(path: &str, interface: &str, method: &str, params: &[&str]) -> Value {
    let Ok(mut cmd) = process::command("busctl") else {
        return Value::Null;
    };
    let args = [
        "--system",
        "--allow-interactive-authorization=no",
        "--json=short",
        "call",
        SERVICE,
        path,
        interface,
        method,
    ];
    if let Ok(out) = process::run(cmd.args(args).args(params), &[], 12 * 1024 * 1024, 4).await
        && out.success
        && let Ok(mut data) = serde_json::from_slice::<Value>(&out.stdout)
        && data["data"][0].is_object()
    {
        return data["data"][0].take();
    }
    Value::Null
}
fn values(props: &Value) -> Value {
    let mut v = json!({});
    if let Some(fields) = props.as_object() {
        for (k, item) in fields {
            v[k] = item["data"].clone()
        }
    }
    v
}
fn stable(name: &str) -> bool {
    ["wwn-", "ata-", "nvme-eui.", "nvme-uuid."]
        .iter()
        .any(|p| name.starts_with(p) && name.len() > p.len())
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._+-".contains(&b))
        && !name
            .rsplit_once("-part")
            .is_some_and(|(_, v)| v.parse::<u64>().is_ok())
}
fn links() -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    let mut choices = paths("/dev/disk/by-id", "");
    choices.sort_by_key(|v| !name(v).starts_with("wwn-"));
    for f in choices {
        if stable(&name(&f))
            && fs::metadata(&f).is_ok_and(|v| v.file_type().is_block_device())
            && let Ok(dev) = fs::canonicalize(&f)
        {
            out.entry(dev.to_string_lossy().into_owned())
                .or_insert_with(|| f.to_string_lossy().into_owned());
        }
    }
    out
}
fn unit(link: &str) -> String {
    format!(
        "happy-bot-smart-{}-{}",
        platform::uid(),
        &store::hash(link.as_bytes())[..24]
    )
}
fn timer(link: &str) -> PathBuf {
    Path::new("/run/systemd/transient").join(format!("{}.timer", unit(link)))
}
fn smartctl() -> Option<&'static str> {
    ["/usr/sbin/smartctl", "/usr/bin/smartctl"]
        .into_iter()
        .find(|path| {
            fs::metadata(path).is_ok_and(|m| {
                m.uid() == 0 && m.is_file() && m.mode() & 0o022 == 0 && m.mode() & 0o111 != 0
            })
        })
}
fn granted(link: &str) -> Option<Value> {
    let started = timer(link).metadata().ok()?.modified().ok()?;
    let file = Path::new("/run").join(unit(link)).join("health.json");
    let meta = file.symlink_metadata().ok()?;
    let stamp = meta.modified().ok()?;
    if !meta.is_file()
        || meta.uid() != 0
        || stamp < started
        || SystemTime::now().duration_since(stamp).ok()? > Duration::from_secs(150)
    {
        return None;
    }
    store::json(&file, Value::Null).ok()
}
fn temperature(v: &Value) -> Value {
    v.as_f64()
        .filter(|v| *v > 0.)
        .map(|n| ((n - 273.15) * 10.).round() / 10.)
        .into()
}
fn record(row: &mut Value, source: &Value, key: &str, label: &str) {
    if source[key].as_u64().unwrap_or_default() != 0 {
        row["issues"][label] = source[key].clone()
    }
}
fn udisks(row: &mut Value, p: &Value, attrs: &Value) {
    row["known"] = true.into();
    row["updated"] = p["SmartUpdated"].clone();
    row["temp"] = temperature(&p["SmartTemperature"]);
    row["high"] = temperature(&attrs["wctemp"]);
    row["critical"] = temperature(&attrs["cctemp"]);
    for v in p["SmartCriticalWarning"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
    {
        row["issues"][v.replace('_', " ")] = 1.into()
    }
    if p["SmartFailing"] == true {
        row["issues"]["SMART failure predicted"] = 1.into()
    }
    if let Some(status) = p["SmartSelftestStatus"].as_str()
        && ["fatal", "error", "fail"]
            .iter()
            .any(|word| status.contains(word))
    {
        row["issues"][format!("Self-test {status}")] = 1.into()
    }
    record(row, p, "SmartNumAttributesFailing", "Failing attributes");
    record(row, p, "SmartNumBadSectors", "Bad sectors");
    record(row, attrs, "media_errors", "Media errors");
    row["error_entries"] = attrs["num_err_log_entries"].clone()
}
fn report(row: &mut Value, data: &Value) {
    let passed = data["smart_status"]["passed"].as_bool();
    row["known"] = passed.is_some().into();
    row["updated"] = data["local_time"]["time_t"].clone();
    if row["access_granted"] == true && passed.is_none() {
        row["access_note"] = "Waiting for a SMART report.".into()
    }
    row["temp"] = data["temperature"]["current"].clone();
    row["high"] = data["temperature"]["op_limit_max"].clone();
    let health = &data["nvme_smart_health_information_log"];
    record(row, health, "media_errors", "Media errors");
    row["error_entries"] = health
        .get("num_err_log_entries")
        .unwrap_or(&data["ata_smart_error_log"]["summary"]["count"])
        .clone();
    if passed == Some(false) {
        row["issues"]["SMART failure predicted"] = 1.into()
    }
    for attr in data["ata_smart_attributes"]["table"]
        .as_array()
        .into_iter()
        .flatten()
    {
        if matches!(attr["id"].as_u64(), Some(5 | 197 | 198))
            && let Some(label) = attr["name"].as_str()
        {
            record(row, &attr["raw"], "value", &label.replace('_', " "))
        }
    }
}

pub(super) async fn scan() -> Vec<Value> {
    let reply = bus(
        "/org/freedesktop/UDisks2",
        "org.freedesktop.DBus.ObjectManager",
        "GetManagedObjects",
        &[],
    )
    .await;
    let mut devices = BTreeMap::new();
    let mut objects = reply.as_object().cloned().unwrap_or_default();
    for obj in objects.values() {
        if !obj[BLOCK].is_object() || obj["org.freedesktop.UDisks2.Partition"].is_object() {
            continue;
        }
        let block = values(&obj[BLOCK]);
        let Some(id) = block["Drive"].as_str() else {
            continue;
        };
        let Some(bytes) = block["Device"].as_array() else {
            continue;
        };
        let dev = bytes
            .iter()
            .filter_map(|n| u8::try_from(n.as_u64()?).ok())
            .take_while(|c| *c != 0)
            .collect::<Vec<_>>();
        if let Ok(path) = String::from_utf8(dev)
            && path.starts_with("/dev/")
            && !path[5..].contains('/')
            && matches!(
                Path::new(&path).components().next_back(),
                Some(std::path::Component::Normal(_))
            )
        {
            devices.insert(id.to_owned(), path);
        }
    }
    for block in paths("/sys/block", "") {
        let dev = format!("/dev/{}", name(&block));
        if !block.join("device").exists() || devices.values().any(|v| v == &dev) {
            continue;
        }
        let Ok(path) = fs::canonicalize(&block) else {
            continue;
        };
        let id = path.to_string_lossy().into_owned();
        let mut model = text(block.join("device/model"));
        if model.is_empty() {
            model = name(&block)
        }
        objects.insert(id.clone(), json!({(DRIVE):{"Model":{"data":model}}}));
        devices.insert(id, dev);
    }
    let links = links();
    let mut result = Vec::new();
    for (id, object) in objects {
        if !object[DRIVE].is_object() {
            continue;
        }
        let info = values(&object[DRIVE]);
        let model = info["Model"].as_str().unwrap_or_default();
        let mut label = if model.is_empty() {
            info["Vendor"].as_str().unwrap_or("Disk")
        } else {
            model
        }
        .to_owned();
        let device = devices.get(&id).map_or("", String::as_str);
        let short = name(Path::new(device));
        if !short.is_empty() {
            label.push_str(&format!(" ({short})"))
        }
        let link = links.get(device);
        let access = link.is_some_and(|l| timer(l).is_file());
        let nvme = object[CTRL].is_object();
        let props = values(if nvme {
            &object[CTRL]
        } else {
            &object["org.freedesktop.UDisks2.Drive.Ata"]
        });
        let temp_key = if nvme && let Some(v) = info["Serial"].as_str().filter(|v| !v.is_empty()) {
            format!("temperature:nvme:{v}")
        } else {
            format!("temperature:{id}")
        };
        let mut row = json!({"id":id,"label":label,"model":model,"temperature_id":temp_key,"rotational":number(Path::new("/sys/class/block").join(short).join("queue/rotational")),"known":false,"temp":null,"updated":0,"issues":{},"high":null,"critical":null,"error_entries":null,"smart_link":link,"access_granted":access,"access_note":""});
        if props["SmartUpdated"].as_u64().unwrap_or_default() > 0 && props["SmartEnabled"] != false
        {
            let attrs = if nvme {
                values(&bus(&id, CTRL, "SmartGetAttributes", &["a{sv}", "0"]).await)
            } else {
                Value::Null
            };
            udisks(&mut row, &props, &attrs);
        } else if let Some(link) = link.filter(|_| access) {
            report(&mut row, &granted(link).unwrap_or_default())
        } else if !device.is_empty()
            && let Some(tool) = smartctl()
            && fs::metadata(device).is_ok_and(|m| m.file_type().is_block_device())
            && nix::unistd::access(Path::new(device), nix::unistd::AccessFlags::R_OK).is_ok()
            && let Ok(out) = process::run(
                tokio::process::Command::new(tool)
                    .args(["-n", "standby", "-H", "-A", "-l", "error", "-j", device]),
                &[],
                1024 * 1024,
                4,
            )
            .await
            && let Ok(data) = serde_json::from_slice::<Value>(&out.stdout)
        {
            report(&mut row, &data)
        }
        row["can_grant"] =
            (link.is_some() && smartctl().is_some() && !access && row["known"] != true).into();
        result.push(row)
    }
    result
}

fn request(link: &str, enable: bool) -> Result<tokio::process::Command> {
    let key = unit(link);
    if !enable {
        let mut cmd = tokio::process::Command::new("/usr/bin/systemctl");
        cmd.args([
            "--system",
            "stop",
            &format!("{key}.timer"),
            &format!("{key}.service"),
        ]);
        return Ok(cmd);
    }
    let tool = smartctl().ok_or_else(|| {
        Fault::new(
            "unavailable",
            "Install smartmontools to grant read-only drive access.",
        )
    })?;
    let login = format!("user@{}.service", platform::uid());
    let mut cmd = tokio::process::Command::new("/usr/bin/systemd-run");
    // The system manager and polkit own authorization. The timer's only
    // payload is the packaged reader with a fixed, read-only argument list.
    // Output is opened inside its root-owned RuntimeDirectory after creation.
    cmd.args([
        "--system",
        &format!("--unit={key}"),
        "--collect",
        "--on-active=1s",
        "--on-unit-inactive=60s",
        "--timer-property=AccuracySec=1s",
        &format!("--timer-property=BindsTo={login}"),
        &format!("--timer-property=After={login}"),
        "--property=Type=oneshot",
        "--property=TimeoutStartSec=20s",
        &format!("--property=RuntimeDirectory={key}"),
        "--property=RuntimeDirectoryMode=0750",
        "--property=RuntimeDirectoryPreserve=yes",
        &format!("--property=Group={}", nix::unistd::Gid::current()),
        "--property=UMask=0027",
        "--property=NoNewPrivileges=yes",
        "--property=ProtectSystem=strict",
        "--property=ProtectHome=yes",
        &format!("--property=ConditionPathExists={link}"),
        "--expand-environment=no",
        "/bin/sh",
        "-c",
        r#"exec "$@" > "$RUNTIME_DIRECTORY/health.json""#,
        "smart-read",
        tool,
        "-n",
        "standby",
        "-H",
        "-A",
        "-l",
        "error",
        "-j",
        link,
    ]);
    Ok(cmd)
}
pub(super) async fn change(s: &Session, r: &Input) -> Result {
    let bad = || {
        Fault::invalid("Choose an available local drive. Refresh if the drive list has changed.")
    };
    let enable = r.body["enable"].as_bool().ok_or_else(bad)?;
    let requested = r.body["drives"]
        .as_array()
        .cloned()
        .unwrap_or_else(|| vec![r.body["drive"].clone()]);
    if requested.is_empty() || requested.len() > 64 {
        return Err(bad());
    }
    let _guard = s.monitor.access.lock().await;
    let available = links();
    let drives = s
        .monitor
        .drives
        .lock()
        .map_err(|_| store::storage())?
        .clone();
    let mut targets = Vec::new();
    let mut seen = HashSet::new();
    for key in &requested {
        let id = key.as_str().ok_or_else(bad)?;
        if !seen.insert(id) {
            continue;
        }
        let drive = drives.iter().find(|row| row["id"] == id).ok_or_else(bad)?;
        let link = drive["smart_link"]
            .as_str()
            .filter(|p| available.values().any(|v| v == p))
            .ok_or_else(bad)?;
        if enable && drive["can_grant"] != true && drive["access_granted"] != true {
            return Err(bad());
        }
        targets.push((id, link));
    }
    let mut changed = Vec::new();
    for (id, link) in targets {
        if timer(link).is_file() != enable {
            if !links().values().any(|p| p == link) {
                return Err(bad());
            }
            let mut cmd = request(link, enable)?;
            let status = process::run(&mut cmd, &[], 65536, 120).await;
            s.monitor.scan.notify_one();
            if status.is_err() || timer(link).is_file() != enable {
                return Ok(
                    json!({"ok":false,"changed":changed,"error":"The system manager did not grant this change. Check authorization and refresh the drive list."}),
                );
            }
        }
        changed.push(id)
    }
    Ok(json!({"ok":true,"changed":changed,"access_granted":enable}))
}
pub(super) async fn watch(s: std::sync::Arc<Session>) {
    loop {
        let rows = scan().await;
        let wait = if rows
            .iter()
            .any(|v| v["access_granted"] == true && v["known"] != true)
        {
            10
        } else {
            60
        };
        if let Ok(mut slot) = s.monitor.drives.lock() {
            *slot = rows
        }
        tokio::select! {
            _=s.monitor.scan.notified()=>{},
            _=tokio::time::sleep(Duration::from_secs(wait))=>{}
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn stable_physical_identities_only() {
        assert!(stable("wwn-0x5000"));
        assert!(stable("nvme-uuid.01234-abcd"));
        assert!(!stable("wwn-0x5000-part2"));
        assert!(!stable("nvme-uuid.123/../dev"));
        assert!(!stable("sda"));
    }
    #[test]
    fn reports_are_normalized() {
        let mut row = json!({"issues":{}});
        udisks(
            &mut row,
            &json!({"SmartUpdated":22,"SmartTemperature":313,"SmartSelftestStatus":"error","SmartNumBadSectors":3}),
            &json!({"wctemp":343,"cctemp":353,"num_err_log_entries":4,"media_errors":2}),
        );
        assert_eq!(row["issues"]["Bad sectors"], 3);
        assert_eq!(row["issues"]["Media errors"], 2);
        assert!((row["high"].as_f64().unwrap() - 69.85).abs() < 0.06);
        let mut row = json!({"issues":{}});
        report(
            &mut row,
            &json!({"smart_status":{"passed":false},"ata_smart_attributes":{"table":[{"id":197,"name":"Pending_Sectors","raw":{"value":4}}]}}),
        );
        assert_eq!(row["issues"]["SMART failure predicted"], 1);
        assert_eq!(row["issues"]["Pending Sectors"], 4);
    }
}
