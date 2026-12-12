//! Each hwmon channel owns its own limits. In particular, AMD control
//! temperatures, chiplet readings and die temperatures are distinct channels.
use super::{number, paths, text};
use happy_bot_core::schema::{SensorRule, Ui};
use serde_json::{Value, json};
use std::{
    collections::{BTreeSet, HashMap},
    fs,
    path::Path,
};

fn scale(raw: i64) -> Option<f64> {
    (-273_150 < raw && raw < 1_000_000).then_some(raw as f64 / 1000.)
}
fn profile(driver: &str, label: &str, unit: &str, framework: bool) -> (String, Option<[i64; 2]>) {
    let temp = unit == "°C";
    let mut limits = None;
    let title = match driver {
        "coretemp" | "k10temp" | "zenpower" if temp => match label.to_ascii_lowercase().as_str() {
            "tctl" => "CPU cooling control",
            "tdie" => "CPU die temperature",
            _ => "CPU temperature",
        },
        "amdgpu" => match label {
            "edge" => {
                if temp {
                    limits = Some([85, 95])
                }
                "GPU edge temperature"
            }
            "junction" => "GPU hot spot",
            "mem" => "GPU memory temperature",
            "vddgfx" => "Graphics core voltage",
            "vddnb" => "Northbridge voltage",
            "PPT" => "Chip power",
            "sclk" => "Graphics core clock",
            "mclk" => "Graphics memory clock",
            _ => "",
        },
        "nvme" if temp && label == "Composite" => {
            limits = Some([75, 85]);
            "Overall SSD temperature"
        }
        "nvme" if temp => "Internal SSD temperature",
        name if temp && name.starts_with("mt") && name.contains("_phy") => {
            limits = Some([80, 90]);
            "Wi-Fi adapter temperature"
        }
        name if temp && name.starts_with("r8169") => {
            limits = Some([80, 90]);
            "Ethernet adapter temperature"
        }
        "acpitz" => "Firmware thermal zone",
        "cros_ec" => {
            if temp && framework {
                let part = match label {
                    "mainboard_power@4d" => "Mainboard power sensor (UTH1)",
                    "mainboard_memory@4d" => "Memory area, underside (QTH1)",
                    "mainboard_ambient@4d" => "Board ambient near CPU core power, top side (QTH2)",
                    "cpu@4c" => "APU temperature",
                    "cpu_virtual@4c" => "Filtered APU temperature for fan control",
                    _ => "",
                };
                if !part.is_empty() {
                    return (part.into(), None);
                }
            }
            if unit == "RPM" {
                "Cooling fan speed"
            } else {
                let mut name = label
                    .split('@')
                    .next()
                    .unwrap_or_default()
                    .replace('_', " ")
                    .to_lowercase();
                if let Some(v) = name.get_mut(..1) {
                    v.make_ascii_uppercase()
                }
                return (name, None);
            }
        }
        name if name.starts_with("ucsi_source_psy") => match unit {
            "V" => "USB-C supply voltage",
            "A" => "USB-C supply current",
            _ => "",
        },
        _ => "",
    };
    (title.into(), limits)
}
fn amd_die_model(cpuinfo: &str) -> Option<&'static str> {
    let names = cpuinfo
        .lines()
        .filter_map(|line| line.split_once(':'))
        .filter(|(key, _)| key.trim() == "model name")
        .map(|(_, v)| v.trim())
        .collect::<BTreeSet<_>>();
    if names.len() != 1 {
        return None;
    }
    let name = names.first()?.to_ascii_lowercase();
    ["AMD Ryzen AI Max+ 395", "AMD Ryzen AI Max 385"]
        .into_iter()
        .find(|model| {
            let Some(tail) = name.strip_prefix(&model.to_ascii_lowercase()) else {
                return false;
            };
            tail.is_empty()
                || [" w/ radeon ", " with radeon "]
                    .iter()
                    .any(|p| tail.strip_prefix(p).is_some_and(|s| !s.trim().is_empty()))
        })
}
fn ssd_profile(v: &mut Value, model: &str) {
    let lower = model.to_ascii_lowercase();
    if matches!(
        lower.strip_prefix("samsung ssd ").unwrap_or(&lower),
        "990 pro 4tb" | "990 pro with heatsink 4tb"
    ) {
        v["advisory_high"] = 70.into();
        v["starting_limits"] = Value::Null
    }
}
fn units(channel: &str) -> Option<(&'static str, f64)> {
    let split = channel.find(|c: char| c.is_ascii_digit())?;
    if !channel[split..].bytes().all(|c| c.is_ascii_digit()) {
        return None;
    }
    Some(match &channel[..split] {
        "temp" => ("°C", 1e3),
        "fan" => ("RPM", 1.),
        "in" => ("V", 1e3),
        "curr" => ("A", 1e3),
        "power" => ("W", 1e6),
        "energy" => ("J", 1e6),
        "humidity" => ("% RH", 1e3),
        "freq" => ("MHz", 1e6),
        _ => return None,
    })
}
fn origin(path: &Path) -> String {
    fs::canonicalize(path)
        .unwrap_or_else(|_| path.to_owned())
        .to_string_lossy()
        .into_owned()
}
pub(super) fn sensors(sys: &Path, cpuinfo: &str) -> Vec<Value> {
    let mut out = Vec::new();
    let dmi = sys.join("class/dmi/id");
    let framework = text(dmi.join("sys_vendor")) == "Framework"
        && text(dmi.join("product_name")) == "Desktop (AMD Ryzen AI Max 300 Series)";
    let model_name = amd_die_model(cpuinfo);
    for chip in paths(sys.join("class/hwmon"), "hwmon") {
        let mut driver = text(chip.join("name"));
        if driver.is_empty() {
            driver = super::name(&chip)
        }
        let device = chip.join("device");
        let model = text(device.join("model"));
        let serial = text(device.join("serial"));
        let base = if !serial.is_empty() {
            serial.clone()
        } else if device.exists() {
            origin(&device)
        } else {
            let folder = fs::canonicalize(&chip).unwrap_or_else(|_| chip.clone());
            origin(folder.parent().unwrap_or(&folder))
        };
        let name = if model.is_empty() {
            driver.clone()
        } else {
            format!(
                "{model} ({})",
                super::name(&fs::canonicalize(&device).unwrap_or(device))
            )
        };
        let entries = paths(&chip, "");
        for path in &entries {
            let filename = super::name(path);
            let Some(prefix) = filename.strip_suffix("_input") else {
                continue;
            };
            let Some((unit, div)) = units(prefix) else {
                continue;
            };
            let read = |suffix: &str| number(chip.join(format!("{prefix}_{suffix}")));
            let mut label = text(chip.join(format!("{prefix}_label")));
            if label.is_empty() {
                label = prefix.to_owned()
            }
            let fault = read("fault") == Some(1);
            let raw = number(path);
            if raw.is_none() && !fault {
                continue;
            }
            let value = if fault {
                None
            } else {
                raw.map(|n| n as f64 / div)
            };
            let alarm = if fault {
                "Sensor fault"
            } else if entries.iter().any(|f| {
                let k = super::name(f);
                k.ends_with("alarm") && k.starts_with(&format!("{prefix}_")) && number(f) == Some(1)
            }) {
                "Hardware alarm"
            } else {
                ""
            };
            let limit = |suffix: &str| {
                read(suffix).and_then(|v| {
                    if unit == "°C" {
                        scale(v)
                    } else {
                        Some(v as f64 / div)
                    }
                })
            };
            let low = limit("min").or_else(|| if unit == "°C" { limit("lcrit") } else { None });
            let high = limit("max");
            let critical = limit("crit");
            let id = if driver == "nvme"
                && !serial.is_empty()
                && prefix == "temp1"
                && label == "Composite"
            {
                format!("temperature:nvme:{serial}")
            } else {
                format!("hwmon:{base}/{driver}/{prefix}")
            };
            let (friendly, starting) = profile(&driver, &label, unit, framework);
            let mut row = json!({"device":name,"id":id,"label":label,"unit":unit,"value":value,"low":low,"high":high,"critical":critical,"alarm":alarm,
                "friendly":friendly,"starting_limits":starting});
            if matches!(driver.as_str(), "k10temp" | "zenpower")
                && unit == "°C"
                && label.eq_ignore_ascii_case("Tdie")
                && high.is_none()
                && critical.is_none()
                && let Some(cpu) = model_name
            {
                row["cpu_model"] = cpu.into();
                row["advisory_high"] = 100.into();
                row["friendly"] = format!("{friendly} ({cpu}, Tjmax 100 °C)").into();
            }
            if driver == "nvme" && label == "Composite" && unit == "°C" {
                ssd_profile(&mut row, &model)
            }
            out.push(row)
        }
    }
    for zone in paths(sys.join("class/thermal"), "thermal_zone") {
        let Some(v) = number(zone.join("temp")).and_then(scale) else {
            continue;
        };
        let mut device = text(zone.join("type"));
        if device.is_empty() {
            device = "Thermal zone".into()
        }
        let label = super::name(&zone);
        let (friendly, starting) = profile(&device, &label, "°C", false);
        let link = zone.join("device");
        let id = format!(
            "thermal:{}",
            origin(if link.exists() { &link } else { &zone })
        );
        let mut row = json!({"id":id,"device":device,"label":label,"value":v,"unit":"°C","low":null,"high":null,"critical":null,"alarm":"","friendly":friendly,"starting_limits":starting});
        for trip in paths(&zone, "trip_point_") {
            let file = super::name(&trip);
            let Some(stem) = file.strip_suffix("_type") else {
                continue;
            };
            let field = match text(&trip).as_str() {
                "critical" => "critical",
                "hot" => "high",
                _ => continue,
            };
            if let Some(n) = number(zone.join(format!("{stem}_temp"))).and_then(scale) {
                row[field] = n.min(row[field].as_f64().unwrap_or(n)).into()
            }
        }
        out.push(row)
    }
    out
}

fn adjust(row: &mut Value, ui: &Ui) {
    let id = row["id"].as_str().unwrap_or_default();
    let rule = match ui.sensor_rules.get(id) {
        Some(SensorRule::Temperature(r)) => Some(r),
        _ => None,
    };
    let mode = rule.map_or("recommended", |r| &r.mode);
    let note = rule.and_then(|r| r.note.as_deref()).unwrap_or_default();
    let mut limits = json!({"low":row["low"],"high":row["high"],"critical":row["critical"]});
    let starter = &row["starting_limits"];
    let suggested = starter.is_array()
        && limits["high"].is_null()
        && limits["critical"].is_null()
        && limits["low"]
            .as_f64()
            .is_none_or(|n| n <= starter[0].as_f64().unwrap_or_default());
    if suggested {
        limits["high"] = starter[0].clone();
        limits["critical"] = starter[1].clone()
    }
    row["raw"] = row["value"].clone();
    row["recommended"] = limits.clone();
    row["suggested"] = suggested.into();
    row["mode"] = mode.into();
    row["note"] = note.into();
    let mut parts = Vec::new();
    for key in ["friendly", "label", "note"] {
        if let Some(item) = row[key].as_str().filter(|s| !s.is_empty())
            && !parts.contains(&item)
        {
            parts.push(item)
        }
    }
    row["display_name"] = parts.join(" · ").into();
    let threshold = |k: &str| rule?.thresholds.get(k)?.as_ref()?.as_f64();
    for key in ["low", "high", "critical"] {
        row[key] = match mode {
            "ignore" => Value::Null,
            "custom" => json!(threshold(key)),
            _ => limits[key].clone(),
        }
    }
    if mode == "ignore" {
        row["value"] = Value::Null;
        row["alarm"] = "".into();
        return;
    }
    let temp = row["unit"] == "°C";
    if mode == "custom"
        && let Some(v) = row["raw"].as_f64()
    {
        row["value"] = (v + threshold("offset").unwrap_or_default()).into();
        row["alarm"] = "".into()
    }
    if row["alarm"] == ""
        && (temp || mode == "custom")
        && let Some(v) = row["value"].as_f64()
    {
        let level = if row["critical"].as_f64().is_some_and(|n| v >= n) {
            "Critical"
        } else if row["high"].as_f64().is_some_and(|n| v >= n) {
            "High"
        } else if row["low"].as_f64().is_some_and(|n| v <= n) {
            "Low"
        } else {
            return;
        };
        let kind = if temp { "temperature" } else { "reading" };
        row["alarm"] = format!("{level} {kind}").into()
    }
}

pub(super) struct Notice {
    key: String,
    state: String,
    pub title: &'static str,
    pub message: String,
    pub urgency: &'static str,
}
#[derive(Default)]
pub(super) struct Alerts {
    warm: HashMap<(String, bool), (f64, f64)>,
    sent: HashMap<String, String>,
    counts: HashMap<String, u64>,
}
fn field<'a>(v: &'a Value, k: &str) -> &'a str {
    v[k].as_str().unwrap_or_default()
}

fn drive_temperatures(rows: &mut Vec<Value>, drives: &[Value]) {
    for drive in drives {
        if !drive["temp"].is_number() || rows.iter().any(|v| v["id"] == drive["temperature_id"]) {
            continue;
        }
        let starting = match drive["rotational"].as_u64() {
            Some(1) => Some([50, 60]),
            Some(0) => Some([70, 80]),
            _ => None,
        };
        let mut row = json!({"device":drive["label"],"id":drive["temperature_id"],"label":"SMART","value":drive["temp"],"unit":"°C","low":null,"high":drive["high"],"critical":drive["critical"],"alarm":"","friendly":"Drive temperature","starting_limits":starting,"smart_report_time":drive["updated"]});
        ssd_profile(&mut row, field(drive, "model"));
        rows.push(row);
    }
}
impl Alerts {
    pub fn sent(&mut self, notice: &Notice) {
        if let Some(key) = notice.key.strip_prefix("entries/")
            && let Ok(count) = notice.state.parse::<u64>()
        {
            self.counts.insert(key.to_owned(), count);
        }
        self.sent.insert(notice.key.clone(), notice.state.clone());
    }
    pub fn observe(
        &mut self,
        mut rows: Vec<Value>,
        mut drives: Vec<Value>,
        ui: &Ui,
        now: f64,
        wall: f64,
    ) -> (Value, Vec<Notice>) {
        drive_temperatures(&mut rows, &drives);
        let mut warm = HashMap::new();
        let mut active = Vec::new();
        for row in &mut rows {
            adjust(row, ui);
            let id = field(row, "id").to_owned();
            let temp = row["unit"] == "°C";
            if if temp {
                !ui.notify_temperature
            } else {
                row["mode"] != "custom"
            } {
                continue;
            }
            let mut advisory = false;
            if row["mode"] == "recommended"
                && let Some(high) = row["advisory_high"].as_f64()
                && row["value"].as_f64().is_some_and(|n| n > high)
            {
                let smart = row.get("smart_report_time").is_some();
                let sample = if smart {
                    row["smart_report_time"].as_f64().unwrap_or_default()
                } else {
                    now
                };
                let gap = if smart { 90. } else { 30. };
                let key = (id.clone(), smart);
                let start = self
                    .warm
                    .get(&key)
                    .filter(|(_, prev)| (0.0..=gap).contains(&(sample - prev)))
                    .map(|(start, _)| *start)
                    .unwrap_or(sample);
                if !smart || sample > 0. && (0.0..=gap).contains(&(wall - sample)) {
                    warm.insert(key, (start, sample));
                    if sample - start >= 60. && row["alarm"] == "" {
                        advisory = true;
                        row["alarm"] = format!("Above {high} °C for one minute").into();
                    }
                }
            }
            let alarm = field(row, "alarm");
            if alarm.is_empty() {
                continue;
            }
            let title = if advisory {
                if row["cpu_model"].is_string() {
                    "CPU temperature advisory"
                } else {
                    "SSD temperature advisory"
                }
            } else if temp {
                "Temperature alert"
            } else {
                "Sensor alert"
            };
            let value = row["value"]
                .as_f64()
                .map(|v| format!(" ({v} {})", field(row, "unit")))
                .unwrap_or_default();
            active.push(Notice {
                key: id,
                state: alarm.to_owned(),
                title,
                message: format!(
                    "{} · {}: {alarm}{value}",
                    field(row, "device"),
                    field(row, "display_name")
                ),
                urgency: if advisory { "normal" } else { "critical" },
            })
        }
        self.warm = warm;
        for drive in &mut drives {
            if drive["temp"].is_number()
                && let Some(v) = rows.iter().find(|v| v["id"] == drive["temperature_id"])
            {
                drive["temp"] = v["value"].clone()
            }
            self.drive_alerts(drive, ui, &mut active);
        }
        self.sent
            .retain(|key, _| active.iter().any(|v| &v.key == key));
        active.retain(|v| self.sent.get(&v.key) != Some(&v.state));
        (
            json!({"sampled":true,"sensors":rows,"drives":drives}),
            active,
        )
    }
    fn drive_alerts(&mut self, drive: &Value, ui: &Ui, active: &mut Vec<Notice>) {
        let id = field(drive, "id");
        let label = field(drive, "label");
        let rule = match ui.sensor_rules.get(&format!("smart:{id}")) {
            Some(SensorRule::Smart(rule)) => Some(rule),
            _ => None,
        };
        let enabled = ui.notify_smart && rule.is_none_or(|r| r.enabled);
        let temp = ui.sensor_rules.get(field(drive, "temperature_id"));
        if enabled && let Some(issues) = drive["issues"].as_object() {
            for (issue, value) in issues {
                if issue == "temperature"
                    && matches!(temp,Some(SensorRule::Temperature(r)) if r.mode!="recommended")
                {
                    continue;
                }
                active.push(Notice {
                    key: format!("smart/{id}/{issue}"),
                    state: value.to_string(),
                    title: "Drive health alert",
                    message: format!("{label}: {issue} ({value})"),
                    urgency: "critical",
                })
            }
        }
        if let Some(count) = drive["error_entries"].as_u64() {
            let old = self.counts.entry(id.to_owned()).or_insert(count);
            let delta = count.saturating_sub(*old);
            if enabled && delta >= rule.map_or(1, |r| r.error_step.max(1)) {
                active.push(Notice {
                    key: format!("entries/{id}"),
                    state: count.to_string(),
                    title: "New drive error log entries",
                    message: format!("{label}: {delta} new"),
                    urgency: "critical",
                })
            } else if !enabled || count < *old {
                *old = count
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use happy_bot_core::Settings;
    fn prefs(doc: Value) -> Ui {
        Settings::parse(
            &serde_json::to_vec(&json!({"ui":doc})).unwrap(),
            Path::new("/home/test"),
        )
        .unwrap()
        .value
        .ui
    }
    fn board() -> tempfile::TempDir {
        let tmp = tempfile::tempdir().unwrap();
        let chip = tmp.path().join("class/hwmon/hwmon7");
        fs::create_dir_all(&chip).unwrap();
        fs::write(chip.join("name"), "k10temp\n").unwrap();
        for (prefix, label) in [("temp1", "Tctl"), ("temp2", "Tdie"), ("temp3", "Tccd1")] {
            fs::write(chip.join(format!("{prefix}_input")), "108000").unwrap();
            fs::write(chip.join(format!("{prefix}_label")), label).unwrap();
        }
        tmp
    }
    #[test]
    fn only_an_exact_die_and_known_processor_get_an_advisory() {
        let tmp = board();
        let ui = prefs(json!({}));
        for model in [
            "AMD Ryzen AI Max+ 395 w/ Radeon 8060S Graphics",
            "AMD Ryzen AI Max 385 with Radeon 8050S Graphics",
        ] {
            let rows = sensors(tmp.path(), &format!("model name : {model}\n").repeat(2));
            assert_eq!(rows.len(), 3);
            let mut alerts = Alerts::default();
            for t in [0., 15., 30., 45., 59., 60., 70.] {
                let (health, notes) = alerts.observe(rows.clone(), vec![], &ui, t, t);
                assert_eq!(notes.len(), usize::from(t == 60.));
                if t == 60. {
                    assert_eq!(notes[0].title, "CPU temperature advisory");
                    assert_eq!(notes[0].urgency, "normal");
                    assert!(notes[0].message.contains("Tdie"));
                    alerts.sent(&notes[0])
                }
                for row in health["sensors"].as_array().unwrap() {
                    assert!(row["high"].is_null() && row["critical"].is_null());
                    if row["label"] != "Tdie" {
                        assert_eq!(row["alarm"], "");
                        assert!(row.get("advisory_high").is_none())
                    }
                }
            }
            for t in [180., 200., 210.] {
                assert!(alerts.observe(rows.clone(), vec![], &ui, t, t).1.is_empty())
            }
        }
        for name in [
            "",
            "Other",
            "AMD Ryzen AI Max 395",
            "AMD Ryzen AI Max+ 395 PRO",
            "AMD Ryzen AI Max 3850",
            "AMD Ryzen AI Max+ 395\nmodel name: Other",
        ] {
            let rows = sensors(tmp.path(), &format!("model name: {name}"));
            assert!(rows.iter().all(|v| v.get("advisory_high").is_none()))
        }
    }
    #[test]
    fn thresholds_faults_rules_and_notification_switches() {
        let tmp = board();
        let chip = tmp.path().join("class/hwmon/hwmon7");
        let cpu = "model name: AMD Ryzen AI Max 385";
        fs::write(chip.join("temp2_max"), "85000").unwrap();
        fs::write(chip.join("temp1_alarm"), "1").unwrap();
        fs::write(chip.join("temp3_fault"), "1").unwrap();
        let rows = sensors(tmp.path(), cpu);
        assert!(rows[1].get("advisory_high").is_none());
        let mut alerts = Alerts::default();
        let (v, notes) = alerts.observe(rows.clone(), vec![], &prefs(json!({})), 0., 0.);
        assert_eq!(notes.len(), 3);
        assert!(notes.iter().all(|n| n.urgency == "critical"));
        assert_eq!(v["sensors"][0]["alarm"], "Hardware alarm");
        assert_eq!(v["sensors"][1]["alarm"], "High temperature");
        assert_eq!(v["sensors"][2]["alarm"], "Sensor fault");
        let ui = prefs(json!({"notify_temperature":false}));
        assert!(
            alerts
                .observe(rows.clone(), vec![], &ui, 0., 0.)
                .1
                .is_empty()
        );
        let ui = prefs(json!({"sensor_rules":{
            (field(&rows[0],"id")):{"mode":"ignore"},
            (field(&rows[1],"id")):{"mode":"custom","note":"die","offset":-10,"high":100}
        }}));
        let (v, notes) = alerts.observe(rows, vec![], &ui, 1., 1.);
        assert_eq!(notes.len(), 1);
        assert!(v["sensors"][0]["value"].is_null());
        assert_eq!(v["sensors"][1]["raw"], 108.);
        assert_eq!(v["sensors"][1]["value"], 98.);
        assert_eq!(v["sensors"][1]["alarm"], "");
    }
    #[test]
    fn advisory_needs_fresh_samples_above_threshold() {
        let ui = prefs(json!({}));
        let mut alerts = Alerts::default();
        let mut drive = json!({"id":"example","temperature_id":"temperature:example","label":"Example","model":"Samsung SSD 990 PRO 4TB","temp":72,"rotational":0,"updated":10});
        for now in [10., 40., 70.] {
            assert!(
                alerts
                    .observe(vec![], vec![drive.clone()], &ui, now, now)
                    .1
                    .is_empty()
            )
        }
        drive["updated"] = 70.into();
        let (_, notes) = alerts.observe(vec![], vec![drive], &ui, 70., 70.);
        assert_eq!(notes[0].title, "SSD temperature advisory");
        let tmp = board();
        let mut rows = sensors(tmp.path(), "model name: AMD Ryzen AI Max 385");
        for t in [0., 30., 40., 60., 80., 90., 100.] {
            rows[1]["value"] = if t == 40. { 100.into() } else { 101.into() };
            assert!(alerts.observe(rows.clone(), vec![], &ui, t, t).1.is_empty())
        }
        assert_eq!(alerts.observe(rows, vec![], &ui, 120., 120.).1.len(), 1)
    }
}
