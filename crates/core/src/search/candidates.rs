//! Convert structured MCP results, JSON text and line-oriented file records
//! to absolute local candidates (`paths::is_local`, so a result can never name
//! a server). The platform must still check the filesystem.
use super::{Outcome, Problem};
use crate::paths::is_local;
use serde_json::{Value, json};
use std::path::PathBuf;

const MAX_CANDIDATES: usize = 256;
const LOCATIONS: [&str; 10] = [
    "path",
    "file_path",
    "filepath",
    "file",
    "filename",
    "uri",
    "url",
    "link",
    "href",
    "location",
];
const TITLES: [&str; 4] = ["title", "name", "caption", "label"];
const EXCERPTS: [&str; 7] = [
    "excerpt",
    "snippet",
    "summary",
    "description",
    "content",
    "text",
    "preview",
];

#[derive(Default)]
pub struct Candidate {
    pub path: PathBuf,
    pub title: String,
    pub snippet: String,
}
impl From<PathBuf> for Candidate {
    fn from(path: PathBuf) -> Self {
        Self {
            path,
            ..Self::default()
        }
    }
}

fn location(raw: &str) -> Option<PathBuf> {
    if raw.chars().any(char::is_control) || raw.len() > 16384 {
        return None;
    }
    let path = if raw.starts_with("file://") {
        url::Url::parse(raw).ok()?.to_file_path().ok()?
    } else {
        PathBuf::from(raw)
    };
    is_local(&path).then_some(path)
}

fn first(item: &Value, keys: &[&str]) -> String {
    let Some(text) = keys
        .iter()
        .filter_map(|key| item[*key].as_str())
        .find(|v| !v.trim().is_empty())
    else {
        return String::new();
    };
    let plain = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if plain.chars().any(|v| v.is_control() || v == '\u{FFFD}') {
        return String::new();
    }
    if plain.chars().count() > 200 {
        format!(
            "{}…",
            plain.chars().take(199).collect::<String>().trim_end()
        )
    } else {
        plain
    }
}

fn collect(value: &Value, found: &mut Vec<Candidate>) {
    if found.len() >= MAX_CANDIDATES {
        return;
    }
    match value {
        Value::Object(fields) => {
            if let Some(path) = LOCATIONS
                .iter()
                .find_map(|key| location(value[*key].as_str()?))
            {
                found.push(Candidate {
                    path,
                    title: first(value, &TITLES),
                    snippet: first(value, &EXCERPTS),
                });
            } else {
                for child in fields.values().filter(|v| v.is_object() || v.is_array()) {
                    collect(child, found);
                }
            }
        }
        Value::Array(items) => {
            for item in items {
                if found.len() >= MAX_CANDIDATES {
                    break;
                }
                if let Some(path) = item.as_str().and_then(location) {
                    found.push(path.into());
                } else {
                    collect(item, found);
                }
            }
        }
        _ => {}
    }
}

fn records(text: &str, found: &mut Vec<Candidate>) {
    if let Ok(value) = serde_json::from_str::<Value>(text) {
        collect(&value, found);
        return;
    }
    let mut item = json!({});
    for line in text.lines().chain(std::iter::once("")) {
        if found.len() >= MAX_CANDIDATES {
            break;
        }
        if line.trim().is_empty() {
            collect(&item, found);
            item = json!({});
        } else if let Some(path) = location(line.trim_start()) {
            found.push(path.into());
        } else if let Some((key, v)) = line.split_once(':') {
            let key = key.trim().to_ascii_lowercase().replace(' ', "_");
            if LOCATIONS.contains(&key.as_str()) && item.get(&key).is_some() {
                collect(&item, found);
                item = json!({});
            }
            if LOCATIONS.contains(&key.as_str())
                || TITLES.contains(&key.as_str())
                || EXCERPTS.contains(&key.as_str())
            {
                item[key] = json!(v.trim());
            }
        }
    }
}

pub fn extract(result: &Value) -> Outcome<Vec<Candidate>> {
    if result.get("isError").is_some_and(|value| value != false) {
        return Err(Problem::failed("The file index reported an error."));
    }
    let mut found = Vec::new();
    if let Some(data) = result.get("structuredContent") {
        collect(data, &mut found);
    }
    if found.is_empty()
        && let Some(parts) = result["content"].as_array()
    {
        for part in parts {
            if part["type"] == "text"
                && let Some(text) = part["text"].as_str()
            {
                records(text, &mut found);
            }
        }
    }
    Ok(found)
}
#[cfg(test)]
mod tests {
    use super::*;
    /// The root of an absolute path here, in slashes as a URL writes it.
    const ROOT: &str = if cfg!(windows) { "C:/" } else { "/" };
    #[test]
    fn parses_only_local_paths_and_preserves_spaces() {
        let url = format!("file:///{}", ROOT.trim_start_matches('/'));
        let data = json!({"structuredContent":{"matches":[
            {"uri":format!("{url}home/demo/Caf%C3%A9%20tax.pdf"),"label":"Tax","summary":"  one\ntwo "},
            {"url":"https://example.invalid"}, {"uri":"file://elsewhere/other"}, {"path":"relative"},
            {"path":format!("{ROOT}bad\nname")},{"uri":format!("{url}bad%00name")}
        ]}});
        let found = extract(&data).unwrap();
        assert_eq!(found.len(), 1);
        assert_eq!(
            found[0].path,
            PathBuf::from(format!("{ROOT}home/demo/Café tax.pdf"))
        );
        assert_eq!(found[0].title, "Tax");
        assert_eq!(found[0].snippet, "one two");
    }
    #[test]
    fn handles_json_and_plain_records() {
        let found = extract(&json!({"content":[
            {"type":"text","text":format!("[{{\"path\":\"{ROOT}first\"}}]")},
            {"type":"text","text":format!("Path: {ROOT}second match\nTitle: Second\n\n{ROOT}third")},
        ]}))
        .unwrap();
        assert_eq!(found.len(), 3);
        assert_eq!(found[1].title, "Second");
        assert!(extract(&json!({"isError":true,"content":[]})).is_err());
    }
}
