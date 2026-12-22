//! Normalizes the panel appearance read by health and settings. Typed controls, event
//! overrides and shortcuts come from the saved UI group. Invalid placements, sensor rules
//! or URLs abort the config load. Defaults depend on the chosen mascot at startup.
use super::{Checked, Choices, valid};
use crate::schema::*;
use std::collections::BTreeSet;
/// Canonical site key and root URL for trusted browser preferences.
/// Never store an individual page, query string or fragment as a pin.
pub fn site_identity(value: &str) -> Option<(String, String)> {
    let mut list = vec![value.to_owned()];
    let seen = sites(&mut list).ok()?;
    Some((seen.into_iter().next()?, list.pop()?))
}
fn sites(list: &mut Vec<String>) -> Checked<BTreeSet<String>> {
    let mut seen = BTreeSet::new();
    let mut sites = Vec::new();
    let error = "'ui': invalid web site preferences: expected an http or https website address";
    for raw in list.iter() {
        valid(
            !raw.chars().any(|c| c.is_ascii_control() || c == '\\'),
            error,
        )?;
        // Python's legacy IDNA codec folds domain names (e.g. ß becomes ss).
        // Only the authority survives in a homepage preference.
        let (scheme, rest) = raw.split_once("://").ok_or(error)?;
        let authority = rest.split(['/', '?', '#']).next().ok_or(error)?;
        valid(!authority.contains(['@', '%']), error)?;
        let authority = caseless::default_case_fold_str(authority);
        let url = url::Url::parse(&format!("{scheme}://{authority}")).map_err(|_| error)?;
        valid(
            matches!(url.scheme(), "http" | "https")
                && url.username().is_empty()
                && url.password().is_none(),
            error,
        )?;
        let host = url.host_str().ok_or(error)?.trim_end_matches('.');
        valid(
            host.starts_with('[')
                || host.len() <= 253
                    && host.split('.').all(|label| {
                        (1..=63).contains(&label.len())
                            && !label.starts_with('-')
                            && !label.ends_with('-')
                            && label
                                .bytes()
                                .all(|b| b.is_ascii_alphanumeric() || b == b'-')
                    }),
            error,
        )?;
        let port = url.port().map(|p| format!(":{p}")).unwrap_or_default();
        let key = if host.matches('.').count() > 1 {
            host.strip_prefix("www.").unwrap_or(host)
        } else {
            host
        };
        if seen.insert(format!("{key}{port}")) {
            sites.push(format!("{}://{host}{port}/", url.scheme()))
        }
    }
    *list = sites;
    Ok(seen)
}
impl Ui {
    pub(super) fn normalize(&mut self, c: &Choices) -> Checked<()> {
        valid(
            c.styles.contains(&self.robot_style),
            "'ui': unknown robot style",
        )?;
        for (k, v, lo, hi) in [
            ("popup_width", self.popup_width, 20, 70),
            ("popup_height", self.popup_height, 12, 50),
            ("floating_size", self.floating_size, 50, 200),
            ("floating_opacity", self.floating_opacity, 15, 100),
            ("floating_x", self.floating_x, -1, 100000),
            ("floating_y", self.floating_y, -1, 100000),
            ("panel_popup_x", self.panel_popup_x, -1, 100000),
            ("panel_popup_y", self.panel_popup_y, -1, 100000),
            ("floating_popup_x", self.floating_popup_x, -1, 100000),
            ("floating_popup_y", self.floating_popup_y, -1, 100000),
        ] {
            valid(
                (lo..=hi).contains(&v),
                format!("'ui': '{k}' must be a whole number from {lo} to {hi}"),
            )?;
        }
        valid(
            self.search_shortcut
                .as_ref()
                .is_none_or(|v| v.len() <= 40 && v.chars().all(|c| c.is_ascii_graphic())),
            "'ui': search_shortcut must be a key combination such as Ctrl+Alt+Space",
        )?;
        let theme = if self.robot_mascot {
            self.robot_style.as_str()
        } else {
            "wand"
        };
        let old_switch_only = self.robot_sounds.is_some() && self.event_sounds.is_none();
        let sounds = self.event_sounds.get_or_insert_default();
        let events = [
            "open",
            "error",
            "complete",
            "alarm",
            "reminder",
            "attention",
            "mic_ready",
            "mic_done",
            "background",
            "nudge",
        ];
        valid(
            sounds.keys().all(|s| events.contains(&s.as_str())),
            "'ui': unknown sound event",
        )?;
        for event in events {
            let enabled = event == "open" && self.robot_sounds == Some(true)
                || !old_switch_only
                    && matches!(event, "alarm" | "reminder" | "attention" | "mic_ready");
            let sound = sounds.entry(event.into()).or_default();
            sound.enabled.get_or_insert(enabled);
            let t = sound.theme.get_or_insert_with(|| theme.into());
            valid(
                c.styles.contains(t) || t == "wand",
                format!("'ui': sound '{event}' needs an enabled switch and a known sound theme"),
            )?;
        }
        self.robot_sounds = sounds["open"].enabled;
        let mut seen = BTreeSet::new();
        valid(
            self.start_screen
                .iter()
                .all(|v| c.start_buttons.contains(v) && seen.insert(v)),
            "'ui': invalid start screen buttons",
        )?;
        let [cols, rows] = self.start_grid;
        valid(
            (1..=4).contains(&cols) && (1..=4).contains(&rows),
            "'ui': 'start_grid' must be [columns, rows], each 1-4",
        )?;
        for (key, &[x, y, w, h]) in &self.start_screen_places {
            valid(
                (c.start_buttons.contains(key) || key == "field")
                    && (1..=cols).contains(&w)
                    && (1..=rows).contains(&h)
                    && (0..=cols - w).contains(&x)
                    && (0..=rows + 1 - h).contains(&y)
                    && (key != "field" || h == 1),
                "invalid Home grid placement",
            )?;
        }
        valid(
            self.imported
                .iter()
                .all(|s| matches!(s.as_str(), "panel" | "app")),
            "'ui': 'imported' may only list panel, app",
        )?;
        self.imported.sort();
        self.imported.dedup();
        let mut zones = BTreeSet::new();
        valid(
            self.clock_zones.len() <= 4
                && self
                    .clock_zones
                    .iter()
                    .all(|name| zones.insert(name) && name.parse::<chrono_tz::Tz>().is_ok()),
            "'ui': 'clock_zones' must list up to 4 time zone names, each once",
        )?;
        valid(
            sites(&mut self.web_pins)?.is_disjoint(&sites(&mut self.web_hidden)?),
            "'ui': a site cannot be both pinned and hidden",
        )?;
        for (name, rule) in &self.sensor_rules {
            valid(!name.is_empty(), "Invalid sensor setting")?;
            match rule {
                SensorRule::Smart(s) => valid(
                    name.starts_with("smart:") && s.error_step > 0,
                    "Choose a positive whole number of new SMART errors",
                )?,
                SensorRule::Temperature(t) => {
                    valid(!name.starts_with("smart:"), "Invalid sensor setting")?;
                    valid(
                        t.note.as_ref().is_none_or(|n| {
                            n.chars().count() <= 160 && !n.chars().any(|c| c < ' ')
                        }),
                        "Use a single line of up to 160 characters for the sensor note",
                    )?;
                    valid(
                        matches!(t.mode.as_str(), "ignore" | "recommended")
                            && t.thresholds.is_empty()
                            || t.mode == "custom"
                                && t.thresholds.keys().all(|k| {
                                    matches!(k.as_str(), "low" | "high" | "critical" | "offset")
                                }),
                        "Choose a valid sensor alert mode",
                    )?;
                    let mut prev = -1e12;
                    for k in ["low", "high", "critical", "offset"] {
                        if let Some(Some(value)) = t.thresholds.get(k) {
                            let n = value
                                .as_f64()
                                .filter(|v| (-1e12..=1e12).contains(v))
                                .ok_or("Enter a finite number for each sensor adjustment")?;
                            valid(
                                k == "offset" || n >= prev,
                                "The high limit must be at least the low limit, and critical must be at least high",
                            )?;
                            prev = n;
                        }
                    }
                }
            }
        }
        Ok(())
    }
}
