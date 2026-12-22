//! Reads the web page a browser window shows through AT-SPI, for the browser
//! and GUI tools.
//!
//! A browser publishes each tab's page as a `document web` element; the
//! selected tab's is the showing one (`showing_document`). `page_text` reads
//! its title, address (`DocURL` or `URI` attribute) and text, replacing each
//! embedded-object character (U+FFFC) with that child's text and putting block
//! children on their own lines, up to a character limit. `page_fields` lists
//! text fields inside the page only, never the browser's address bar.
//! `focus_page_field` moves the keyboard focus into one field by label and
//! never into a password field. `focused_page_field` names the page field that
//! holds the focus, which is where typed text would go. Built on the helpers
//! of `atspi.rs`; every call is a bounded async D-Bus round trip.
use super::{
    Error, MAX_CHILDREN, MAX_DEPTH, MAX_NODES, Node, Outcome, clean, find_window, grab_focus, has,
    label_of, name, read_text, role, states, value_of,
};
use serde_json::{Value, json};
use zbus::Connection;

const BLOCK_ROLES: &[&str] = &[
    "paragraph",
    "heading",
    "section",
    "list",
    "list item",
    "table",
    "table row",
    "block quote",
    "article",
    "form",
    "landmark",
    "separator",
    "caption",
    "description list",
    "footer",
    "header",
];
const FIELD_ROLES: &[&str] = &["entry", "text", "password text", "combo box", "spin button"];
const EMBEDDED: char = '\u{fffc}';
const SHOWING: u32 = 25;
const EDITABLE: u32 = 7;
const FOCUSED: u32 = 12;

async fn showing_document(c: &Connection, window: &Node) -> Outcome<Node> {
    let mut stack = vec![(window.clone(), 0usize)];
    let mut visited = 0;
    while let Some((node, depth)) = stack.pop() {
        if visited >= MAX_NODES {
            break;
        }
        visited += 1;
        let Ok(r) = role(c, &node).await else {
            continue;
        };
        if r == "document web" && has(states(c, &node).await, SHOWING) {
            return Ok(node);
        }
        if depth < MAX_DEPTH {
            let kids = super::children(c, &node).await;
            stack.extend(
                kids.into_iter()
                    .take(MAX_CHILDREN)
                    .rev()
                    .map(|k| (k, depth + 1)),
            );
        }
    }
    Err(Error::Unavailable(
        "no web page is showing in that window".into(),
    ))
}
async fn has_iface(c: &Connection, node: &Node, name: &str) -> bool {
    let list: Vec<String> = super::call(c, node, "org.a11y.atspi.Accessible", "GetInterfaces", &())
        .await
        .unwrap_or_default();
    list.iter().any(|i| i == &format!("org.a11y.atspi.{name}"))
}
struct Reader<'a> {
    c: &'a Connection,
    parts: String,
    size: usize,
    limit: usize,
    nodes: usize,
}
impl Reader<'_> {
    fn add(&mut self, text: &str) {
        if self.size < self.limit {
            let piece: String = text.chars().take(self.limit - self.size).collect();
            self.size += piece.chars().count();
            self.parts.push_str(&piece);
        }
    }
    async fn walk(&mut self, node: Node, depth: usize) {
        self.nodes += 1;
        if self.size >= self.limit || self.nodes > MAX_NODES || depth > MAX_DEPTH {
            return;
        }
        let text = if has_iface(self.c, &node, "Text").await {
            match read_text(self.c, &node, 1_000_000).await {
                Ok((t, _)) => t,
                Err(_) => return,
            }
        } else {
            String::new()
        };
        let children: Vec<Node> = super::children(self.c, &node)
            .await
            .into_iter()
            .take(MAX_CHILDREN)
            .collect();
        if text.is_empty() {
            for child in children {
                Box::pin(self.walk(child, depth + 1)).await;
            }
            return;
        }
        let mut embedded = children.into_iter();
        let mut piece = String::new();
        for ch in text.chars() {
            if ch != EMBEDDED {
                piece.push(ch);
                continue;
            }
            self.add(&std::mem::take(&mut piece));
            let Some(child) = embedded.next() else {
                continue;
            };
            let block = role(self.c, &child)
                .await
                .is_ok_and(|r| BLOCK_ROLES.contains(&r.as_str()));
            if block {
                self.add("\n");
            }
            Box::pin(self.walk(child, depth + 1)).await;
            if block {
                self.add("\n");
            }
        }
        self.add(&piece);
    }
}
fn tidy(raw: &str) -> String {
    let mut spaced = String::new();
    let mut last_blank = false;
    for c in raw.chars() {
        let blank = c == ' ' || c == '\t';
        if blank && last_blank {
            continue;
        }
        spaced.push(if blank { ' ' } else { c });
        last_blank = blank;
    }
    // Python: re.sub(r"\n\s*\n+", "\n\n", text).strip()
    let mut out = String::new();
    let chars: Vec<char> = spaced.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        if chars[i] == '\n' {
            let mut j = i + 1;
            while j < chars.len() && chars[j].is_whitespace() {
                j += 1;
            }
            let newlines = chars[i..j].iter().filter(|c| **c == '\n').count();
            if newlines >= 2 {
                // Trailing whitespace after the last newline belongs to the next line.
                let last = i + chars[i..j].iter().rposition(|c| *c == '\n').unwrap();
                out.push_str("\n\n");
                i = last + 1;
                continue;
            }
        }
        out.push(chars[i]);
        i += 1;
    }
    out.trim().to_owned()
}
/// `{"title", "url", "text", "truncated"}` of the page a browser window shows.
pub(in super::super) async fn page_text(pid: i64, title: &str, limit: usize) -> Outcome<Value> {
    let (c, _, window) = find_window(pid, title, false).await?;
    let document = showing_document(&c, &window).await?;
    let mut url = String::new();
    for key in ["DocURL", "URI"] {
        url = super::call::<_, String>(
            &c,
            &document,
            "org.a11y.atspi.Document",
            "GetAttributeValue",
            &(key,),
        )
        .await
        .unwrap_or_default();
        if !url.is_empty() {
            break;
        }
    }
    let mut reader = Reader {
        c: &c,
        parts: String::new(),
        size: 0,
        limit,
        nodes: 0,
    };
    reader.walk(document.clone(), 0).await;
    Ok(
        json!({"title": name(&c, &document).await, "url": url, "text": tidy(&reader.parts), "truncated": reader.size >= limit}),
    )
}
async fn fields_of(c: &Connection, document: &Node) -> Vec<(String, String, Node)> {
    let mut found = vec![];
    let mut stack = vec![(document.clone(), 0usize)];
    while let Some((node, depth)) = stack.pop() {
        if found.len() >= MAX_CHILDREN {
            break;
        }
        let Ok(r) = role(c, &node).await else {
            continue;
        };
        if FIELD_ROLES.contains(&r.as_str())
            && (has_iface(c, &node, "EditableText").await || has(states(c, &node).await, EDITABLE))
        {
            let mut label = name(c, &node).await;
            if label.is_empty() {
                label = label_of(c, &node).await;
            }
            found.push((label, r, node.clone()));
        }
        if depth < MAX_DEPTH {
            let kids = super::children(c, &node).await;
            stack.extend(
                kids.into_iter()
                    .take(MAX_CHILDREN)
                    .rev()
                    .map(|k| (k, depth + 1)),
            );
        }
    }
    found
}
/// The text fields of the page: `[{"label", "role", "value"}]`, passwords without a value.
pub(in super::super) async fn page_fields(pid: i64, title: &str) -> Outcome<Vec<Value>> {
    let (c, _, window) = find_window(pid, title, false).await?;
    let document = showing_document(&c, &window).await?;
    let mut out = vec![];
    for (label, r, node) in fields_of(&c, &document).await {
        let value = if r == "password text" {
            String::new()
        } else {
            let ifaces: Vec<String> =
                super::call(&c, &node, "org.a11y.atspi.Accessible", "GetInterfaces", &())
                    .await
                    .unwrap_or_default();
            value_of(&c, &node, true, &r, states(&c, &node).await, &ifaces).await
        };
        out.push(json!({"label": label, "role": r, "value": value}));
    }
    Ok(out)
}
/// The page field holding the keyboard focus, as `{"label", "role"}`, else `None`.
pub(in super::super) async fn focused_page_field(pid: i64, title: &str) -> Outcome<Option<Value>> {
    let (c, _, window) = find_window(pid, title, false).await?;
    let document = showing_document(&c, &window).await?;
    for (label, r, node) in fields_of(&c, &document).await {
        if has(states(&c, &node).await, FOCUSED) {
            return Ok(Some(json!({"label": label, "role": r})));
        }
    }
    Ok(None)
}
/// Focus the field labelled `label`: "focused", "missing", "ambiguous" or "password".
pub(in super::super) async fn focus_page_field(
    pid: i64,
    title: &str,
    label: &str,
) -> Outcome<&'static str> {
    let (c, _, window) = find_window(pid, title, false).await?;
    let document = showing_document(&c, &window).await?;
    let fields = fields_of(&c, &document).await;
    let key = clean(label).to_lowercase();
    let exact: Vec<_> = fields
        .iter()
        .filter(|f| f.0.to_lowercase() == key)
        .collect();
    let close = if exact.is_empty() {
        fields
            .iter()
            .filter(|f| !key.is_empty() && f.0.to_lowercase().contains(&key))
            .collect()
    } else {
        exact
    };
    match close.as_slice() {
        [] => Ok("missing"),
        [_, _, ..] => Ok("ambiguous"),
        [(_, r, _)] if r == "password text" => Ok("password"),
        [(_, _, node)] => Ok(if grab_focus(&c, node).await {
            "focused"
        } else {
            "missing"
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::tidy;
    #[test]
    fn page_text_collapses_like_the_reference() {
        assert_eq!(
            tidy("  Title\n\n \n  Body\t\t text\nnext "),
            "Title\n\n Body text\nnext"
        );
    }
}
