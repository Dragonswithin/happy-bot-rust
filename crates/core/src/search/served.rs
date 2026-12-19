//! The tools Happy Bot's own search servers offer, as the reference serves
//! them (`file_index_server.TOOL`, `web_search_server.TOOL`), and the text
//! of their results. `happy-bot file-index-serve` and `web-search-serve`
//! (crates/cli/src/mcp.rs) answer with these, and the daemon bridges the
//! same servers for a chat without starting them (`tools::Connected`), so a
//! model sees the same tool either way.
use serde_json::{Value, json};

/// Results a call returns when it names no limit.
pub const DEFAULT_LIMIT: usize = 8;
/// The most results a file search returns (`file_index_server.MAX_LIMIT`).
pub const MAX_FILE_LIMIT: usize = 50;
/// The most results a web search returns (`web_search_server.MAX_LIMIT`).
pub const MAX_WEB_LIMIT: usize = 20;

/// Which of the two servers.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Files,
    Web,
}
impl Kind {
    /// The kind of a `happy-bot` server from its first argument.
    pub fn of(first_argument: &str) -> Option<Self> {
        match first_argument {
            "file-index-serve" => Some(Self::Files),
            "web-search-serve" => Some(Self::Web),
            _ => None,
        }
    }
    pub fn tool_name(self) -> &'static str {
        match self {
            Self::Files => "find_files",
            Self::Web => "search",
        }
    }
    /// The `tools/list` entry.
    pub fn tool(self) -> Value {
        match self {
            Self::Files => json!({"name":"find_files",
                "description":"Find the user's files and folders by name (and, with KDE's file index, by words inside documents). Returns paths.",
                "inputSchema":{"type":"object","properties":{
                    "query":{"type":"string","description":"Words in the file's name, or in the document"},
                    "limit":{"type":"integer","description":format!("Most results to return (default {DEFAULT_LIMIT})")}},
                    "required":["query"]}}),
            Self::Web => json!({"name":"search",
                "description":"Search the web through SearXNG. Returns pages with their titles, addresses and a short extract.",
                "inputSchema":{"type":"object","properties":{
                    "query":{"type":"string","description":"What to search for"},
                    "limit":{"type":"integer","description":format!("Most results to return (default {DEFAULT_LIMIT})")}},
                    "required":["query"]}}),
        }
    }
    /// The call's limit: its `limit`, or the default, kept in range.
    pub fn limit(self, arguments: &Value) -> usize {
        let most = match self {
            Self::Files => MAX_FILE_LIMIT,
            Self::Web => MAX_WEB_LIMIT,
        };
        arguments["limit"]
            .as_i64()
            .filter(|n| *n != 0)
            .unwrap_or(DEFAULT_LIMIT as i64)
            .clamp(1, most as i64) as usize
    }
}

/// One file result, `{"path", "name"}`.
pub fn file_row(path: &str) -> Value {
    let name = path.rsplit('/').next().unwrap_or(path);
    json!({"path":path,"name":name})
}
/// One web result, `{"title", "url", "snippet"}`, bounded as the reference does.
pub fn web_row(title: &str, url: &str, content: &str) -> Value {
    let title = if title.is_empty() { url } else { title };
    let snippet = content.split_whitespace().collect::<Vec<_>>().join(" ");
    json!({"title":title.chars().take(300).collect::<String>(),"url":url,
        "snippet":snippet.chars().take(500).collect::<String>()})
}
/// The call's text: `{"results": [...]}` as Python's `json.dumps` writes
/// it, keys in the rows' reference order.
pub fn results_text(kind: Kind, rows: &[Value]) -> String {
    let keys: &[&str] = match kind {
        Kind::Files => &["path", "name"],
        Kind::Web => &["title", "url", "snippet"],
    };
    let rows = rows
        .iter()
        .map(|row| {
            let fields = keys
                .iter()
                .map(|k| {
                    format!(
                        "{}: {}",
                        ascii(k),
                        ascii(row[*k].as_str().unwrap_or_default())
                    )
                })
                .collect::<Vec<_>>()
                .join(", ");
            format!("{{{fields}}}")
        })
        .collect::<Vec<_>>();
    format!("{{\"results\": [{}]}}", rows.join(", "))
}
/// A JSON string with every non-ASCII character escaped, as Python's
/// default `json.dumps` writes it.
fn ascii(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 2);
    for c in json!(text).to_string().chars() {
        if c.is_ascii() {
            out.push(c);
        } else {
            let mut units = [0u16; 2];
            for unit in c.encode_utf16(&mut units) {
                out.push_str(&format!("\\u{unit:04x}"));
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn results_read_as_the_reference_writes_them() {
        let rows = [file_row("/home/u/Café 😀.txt")];
        assert_eq!(
            results_text(Kind::Files, &rows),
            r#"{"results": [{"path": "/home/u/Caf\u00e9 \ud83d\ude00.txt", "name": "Caf\u00e9 \ud83d\ude00.txt"}]}"#
        );
        let web = [web_row("", "https://e.example/a", " one\n two ")];
        assert_eq!(
            results_text(Kind::Web, &web),
            r#"{"results": [{"title": "https://e.example/a", "url": "https://e.example/a", "snippet": "one two"}]}"#
        );
    }

    #[test]
    fn limits_default_and_clamp() {
        assert_eq!(Kind::Files.limit(&json!({})), 8);
        assert_eq!(Kind::Files.limit(&json!({"limit":500})), 50);
        assert_eq!(Kind::Web.limit(&json!({"limit":500})), 20);
        assert_eq!(Kind::Web.limit(&json!({"limit":-3})), 1);
    }
}
