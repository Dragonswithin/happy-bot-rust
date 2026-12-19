//! KDE's own settings schemas: which settings exist, what they mean and
//! which values they accept, ported from Happy Bot KDE `kde_schemas.py`.
//!
//! Every System Settings page and many KDE programs describe their settings
//! in KConfigXT `.kcfg` files under `share/config.kcfg` of `XDG_DATA_HOME`
//! and each `XDG_DATA_DIRS` entry. `settings` parses them once per process
//! (the schemas change only with package updates). Schemas whose file is
//! chosen at run time are used only when `ARG_FILES` names it; entries and
//! groups with parameters are skipped because their real names are unknown.
//! An unreadable or malformed schema is skipped. Nothing here writes a file.
//!
//! `search` ranks settings by the user's words, `find` looks one up exactly
//! and `checked_value` converts a value to the text KConfig stores or names
//! what is allowed. The `find_desktop_setting` and `change_desktop_setting`
//! tools in `kde` are the only callers.
use std::{
    collections::{BTreeSet, HashMap},
    path::{Path, PathBuf},
    sync::OnceLock,
};

const ARG_FILES: &[(&str, &str)] = &[
    ("kwin.kcfg", "kwinrc"),
    ("nightlightsettings.kcfg", "kwinrc"),
];
/// Settings files of single applications. On a tie the desktop's own come first.
pub(super) const APP_FILES: &[&str] = &[
    "arkrc",
    "dolphinrc",
    "kcalcrc",
    "spectaclerc",
    "ffmpegthumbsrc",
    "jpegcreatorrc",
    "systemmonitorrc",
    "kwalletrc",
    "systemsettingsrc",
];
const NUMBER_TYPES: &[&str] = &["Int", "UInt", "IntList", "Double", "LongLong", "ULongLong"];

#[derive(Clone, Debug, Default)]
pub(super) struct Setting {
    pub file: String,
    pub group: String,
    pub key: String,
    pub kind: String,
    pub label: String,
    pub default: String,
    pub choices: Vec<String>,
    pub minimum: Option<f64>,
    pub maximum: Option<f64>,
    pub schema: String,
    pub words: BTreeSet<String>,
    pub context: BTreeSet<String>,
}
fn number(v: Option<f64>) -> String {
    match v {
        None => String::new(),
        Some(n) if n.fract() == 0. && n.abs() < 1e15 => format!("{}", n as i64),
        Some(n) => format!("{n}"),
    }
}
impl Setting {
    pub(super) fn describe(&self) -> String {
        let allowed = if !self.choices.is_empty() {
            format!("one of {}", self.choices.join(", "))
        } else if self.minimum.is_some() && self.maximum.is_some() {
            format!(
                "{} from {} to {}",
                self.kind,
                number(self.minimum),
                number(self.maximum)
            )
        } else {
            self.kind.clone()
        };
        let mut text = format!("{} [{}] {}: {allowed}", self.file, self.group, self.key);
        if !self.default.is_empty() {
            text += &format!(", default {}", self.default)
        }
        if !self.label.is_empty() {
            text += &format!(". {}", self.label)
        }
        text
    }
}
pub(super) fn words(text: &str) -> Vec<String> {
    text.to_lowercase()
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .collect()
}
/// "MouseBindings" to "Mouse Bindings": a space between a lower-case letter and a capital.
fn spaced(name: &str) -> String {
    let mut out = String::new();
    let mut lower = false;
    for c in name.chars() {
        if lower && c.is_ascii_uppercase() {
            out.push(' ')
        }
        lower = c.is_ascii_lowercase();
        out.push(c)
    }
    out
}
fn collapse(node: Option<roxmltree::Node>) -> String {
    node.and_then(|n| n.text())
        .unwrap_or_default()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}
fn child<'a, 'i>(node: roxmltree::Node<'a, 'i>, name: &str) -> Option<roxmltree::Node<'a, 'i>> {
    node.children()
        .find(|c| c.is_element() && c.tag_name().name() == name)
}
fn float(text: &str) -> Option<f64> {
    text.parse::<f64>().ok().filter(|v| v.is_finite())
}
pub(super) fn parse(path: &Path, xml: &str) -> Vec<Setting> {
    let options = roxmltree::ParsingOptions {
        allow_dtd: true,
        ..Default::default()
    };
    let Ok(doc) = roxmltree::Document::parse_with_options(xml, options) else {
        return vec![];
    };
    let root = doc.root_element();
    let schema = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or_default();
    let stem = schema.strip_suffix(".kcfg").unwrap_or(schema);
    let source = child(root, "kcfgfile");
    let file = match source {
        Some(s) if s.attribute("arg") != Some("true") => s.attribute("name").unwrap_or_default(),
        _ => ARG_FILES
            .iter()
            .find(|(k, _)| *k == schema)
            .map_or("", |(_, v)| v),
    };
    if file.is_empty() {
        return vec![];
    }
    let mut found = vec![];
    for group in root
        .children()
        .filter(|c| c.is_element() && c.tag_name().name() == "group")
    {
        let group_name = group.attribute("name").unwrap_or_default();
        if group_name.is_empty() || group_name.contains("$(") {
            continue;
        }
        for entry in group
            .children()
            .filter(|c| c.is_element() && c.tag_name().name() == "entry")
        {
            let key = entry
                .attribute("key")
                .filter(|s| !s.is_empty())
                .or_else(|| entry.attribute("name"))
                .unwrap_or_default();
            if key.is_empty() || key.contains("$(") || child(entry, "parameter").is_some() {
                continue;
            }
            let choices = child(entry, "choices")
                .map(|c| {
                    c.children()
                        .filter(|n| n.is_element() && n.tag_name().name() == "choice")
                        .filter_map(|n| n.attribute("name").filter(|s| !s.is_empty()))
                        .map(str::to_owned)
                        .collect()
                })
                .unwrap_or_default();
            let label = collapse(child(entry, "label"));
            let mut explanation = collapse(child(entry, "whatsthis"));
            if explanation.is_empty() {
                explanation = collapse(child(entry, "tooltip"))
            }
            let words: BTreeSet<String> =
                self::words(&format!("{label} {} {}", spaced(key), spaced(group_name)))
                    .into_iter()
                    .collect();
            let context = self::words(&format!("{explanation} {stem}"))
                .into_iter()
                .filter(|w| !words.contains(w))
                .collect();
            found.push(Setting {
                file: file.into(),
                group: group_name.into(),
                key: key.into(),
                kind: entry.attribute("type").unwrap_or("String").into(),
                label,
                default: collapse(child(entry, "default")),
                choices,
                minimum: float(&collapse(child(entry, "min"))),
                maximum: float(&collapse(child(entry, "max"))),
                schema: schema.into(),
                words,
                context,
            })
        }
    }
    found
}
fn schema_dirs() -> Vec<PathBuf> {
    let home = happy_bot_platform::home();
    let mut roots = vec![happy_bot_platform::xdg(
        "XDG_DATA_HOME",
        &home.join(".local/share"),
    )];
    let dirs = std::env::var("XDG_DATA_DIRS")
        .ok()
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "/usr/local/share:/usr/share".into());
    roots.extend(dirs.split(':').filter(|s| !s.is_empty()).map(PathBuf::from));
    roots.into_iter().map(|r| r.join("config.kcfg")).collect()
}
/// Every setting in the installed schemas. The first schema to describe a
/// file, group and key wins.
pub(super) fn settings() -> &'static [Setting] {
    static ALL: OnceLock<Vec<Setting>> = OnceLock::new();
    ALL.get_or_init(|| {
        let mut seen = HashMap::new();
        let mut order = vec![];
        for folder in schema_dirs() {
            let Ok(entries) = std::fs::read_dir(&folder) else {
                continue;
            };
            let mut paths: Vec<_> = entries
                .flatten()
                .map(|e| e.path())
                .filter(|p| p.extension().is_some_and(|e| e == "kcfg"))
                .collect();
            paths.sort();
            for path in paths {
                let Ok(bytes) = happy_bot_core::read_regular(&path, 4 * 1024 * 1024) else {
                    continue;
                };
                let Ok(xml) = String::from_utf8(bytes) else {
                    continue;
                };
                for s in parse(&path, &xml) {
                    let id = (s.file.clone(), s.group.clone(), s.key.clone());
                    if let std::collections::hash_map::Entry::Vacant(slot) = seen.entry(id.clone())
                    {
                        order.push(id);
                        slot.insert(s);
                    }
                }
            }
        }
        order
            .into_iter()
            .filter_map(|id| seen.remove(&id))
            .collect()
    })
}
/// A word of the label, key or group counts 3 (2 when it only starts one),
/// a word of the explanation or schema name 1.
fn score(setting: &Setting, wanted: &[String]) -> i64 {
    let mut total = 0;
    for word in wanted {
        let mut word = word.as_str();
        if word.ends_with('s')
            && word.len() > 3
            && !setting.words.contains(word)
            && setting.words.contains(&word[..word.len() - 1])
        {
            word = &word[..word.len() - 1]
        }
        if setting.words.contains(word) {
            total += 3
        } else if setting.words.iter().any(|k| k.starts_with(word)) {
            total += 2
        } else if setting.context.iter().any(|k| k.starts_with(word)) {
            total += 1
        }
    }
    total
}
/// Settings (and `extra` ones) ranked by `score`. Only those at least half
/// as good as the best are returned.
pub(super) fn search<'a>(words: &str, limit: usize, all: &[&'a Setting]) -> Vec<&'a Setting> {
    let wanted: Vec<String> = self::words(words)
        .into_iter()
        .filter(|w| w.len() > 1)
        .collect();
    if wanted.is_empty() {
        return vec![];
    }
    let mut scored: Vec<_> = all.iter().map(|s| (score(s, &wanted), *s)).collect();
    scored.sort_by(|(a, x), (b, y)| {
        b.cmp(a)
            .then(
                APP_FILES
                    .contains(&x.file.as_str())
                    .cmp(&APP_FILES.contains(&y.file.as_str())),
            )
            .then_with(|| x.file.cmp(&y.file))
            .then_with(|| x.group.cmp(&y.group))
            .then_with(|| x.key.cmp(&y.key))
    });
    let best = scored.first().map_or(0, |v| v.0);
    if best == 0 {
        return vec![];
    }
    scored
        .into_iter()
        .filter(|(s, _)| s * 2 >= best)
        .take(limit)
        .map(|(_, s)| s)
        .collect()
}
pub(super) fn find(file: &str, group: &str, key: &str) -> Option<&'static Setting> {
    settings()
        .iter()
        .find(|s| s.file == file && s.group == group && s.key == key)
}
/// `value` as KConfig stores it for `setting`, or the reason it is refused.
pub(super) fn checked_value(
    setting: &Setting,
    value: &serde_json::Value,
) -> Result<String, String> {
    let key = &setting.key;
    let text = match value {
        serde_json::Value::String(s) => s.clone(),
        serde_json::Value::Bool(b) => if *b { "True" } else { "False" }.into(),
        serde_json::Value::Number(n) => n
            .as_i64()
            .map(|v| v.to_string())
            .unwrap_or_else(|| number(n.as_f64())),
        _ => String::new(),
    };
    if setting.kind == "Bool" {
        if let Some(b) = value.as_bool() {
            return Ok(b.to_string());
        }
        let lower = text.to_lowercase();
        if matches!(lower.as_str(), "true" | "false") {
            return Ok(lower);
        }
        return Err(format!("{key} is true or false"));
    }
    if !setting.choices.is_empty() {
        return setting
            .choices
            .iter()
            .find(|c| c.to_lowercase() == text.to_lowercase())
            .cloned()
            .ok_or_else(|| format!("{key} is one of {}", setting.choices.join(", ")));
    }
    if NUMBER_TYPES.contains(&setting.kind.as_str()) && setting.kind != "IntList" {
        let n = if value.is_boolean() {
            None
        } else {
            float(text.trim())
        };
        let double = setting.kind == "Double";
        let Some(n) = n.filter(|n| double || n.fract() == 0.) else {
            return Err(format!(
                "{key} is a {}",
                if double { "number" } else { "whole number" }
            ));
        };
        if setting.kind == "UInt" && n < 0. {
            return Err(format!("{key} cannot be negative"));
        }
        if setting.minimum.is_some_and(|m| n < m) || setting.maximum.is_some_and(|m| n > m) {
            return Err(format!(
                "{key} is from {} to {}",
                number(setting.minimum),
                number(setting.maximum)
            ));
        }
        return Ok(number(Some(n)));
    }
    if value.is_null()
        || value.is_boolean()
        || value.is_array()
        || value.is_object()
        || text.contains('\n')
    {
        return Err(format!("{key} is one line of text"));
    }
    Ok(text)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const KCFG: &str = r#"<?xml version="1.0"?>
<!DOCTYPE kcfg SYSTEM "http://www.kde.org/standards/kcfg/1.0/kcfg.dtd">
<kcfg xmlns="http://www.kde.org/standards/kcfg/1.0">
  <kcfgfile name="kdeglobals"/>
  <group name="KDE">
    <entry name="AnimationDurationFactor" type="Double">
      <label>Animation speed</label><default>1.0</default><min>0</min><max>8</max>
    </entry>
    <entry name="SingleClick" type="Bool"><label>Single click to open files</label><default>false</default></entry>
    <entry name="Mode" type="Enum"><choices><choice name="Fast"/><choice name="Slow"/></choices></entry>
    <entry name="Item$(n)" type="String"/>
    <entry name="Delay" type="UInt"><whatsthis>Wait before
      the   tooltip</whatsthis></entry>
  </group>
  <group name="Per$(x)"><entry name="Hidden" type="Bool"/></group>
</kcfg>"#;

    #[test]
    fn schema_entries_values_and_ranking() {
        let all = parse(Path::new("/x/kdeglobals.kcfg"), KCFG);
        assert_eq!(all.len(), 4);
        let speed = &all[0];
        assert_eq!(
            speed.describe(),
            "kdeglobals [KDE] AnimationDurationFactor: Double from 0 to 8, default 1.0. Animation speed"
        );
        assert_eq!(checked_value(speed, &json!(0.25)).unwrap(), "0.25");
        assert_eq!(checked_value(speed, &json!("2")).unwrap(), "2");
        assert_eq!(
            checked_value(speed, &json!(9)).unwrap_err(),
            "AnimationDurationFactor is from 0 to 8"
        );
        assert_eq!(checked_value(&all[1], &json!(true)).unwrap(), "true");
        assert_eq!(checked_value(&all[1], &json!("FALSE")).unwrap(), "false");
        assert!(checked_value(&all[1], &json!(1)).is_err());
        assert_eq!(checked_value(&all[2], &json!("slow")).unwrap(), "Slow");
        assert_eq!(
            checked_value(&all[3], &json!(-1)).unwrap_err(),
            "Delay cannot be negative"
        );
        assert_eq!(
            checked_value(&all[3], &json!(1.5)).unwrap_err(),
            "Delay is a whole number"
        );
        assert!(all[3].context.contains("tooltip"));
        let refs: Vec<&Setting> = all.iter().collect();
        let found = search("animation speeds", 10, &refs);
        assert_eq!(found[0].key, "AnimationDurationFactor");
        assert_eq!(search("single click", 10, &refs)[0].key, "SingleClick");
        assert!(search("zz", 10, &refs).is_empty());
        assert!(
            parse(
                Path::new("/x/kwin.kcfg"),
                "<kcfg><kcfgfile arg=\"true\"/></kcfg>"
            )
            .is_empty()
        );
        assert!(parse(Path::new("/x/bad.kcfg"), "<kcfg>").is_empty());
    }
}
