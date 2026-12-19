//! A small, forgiving HTML tokenizer for the article text view
//! (`article.rs`), standing in for the reference's use of Python's
//! `HTMLParser`.
//!
//! `tokens` splits a page into start tags (name and attributes lower-cased,
//! values unescaped, a trailing `/` noted), end tags and text. Comments,
//! declarations and processing instructions are dropped; the contents of
//! `script` and `style` are raw text up to their end tag and never become text
//! tokens. A `<` that does not start a tag is text. `unescape` decodes numeric
//! character references and the common named ones, leaving unknown ones as
//! written, as Python's `html.unescape` does. Any input is accepted; nothing
//! here fails or performs I/O.
const ENTITIES: &[(&str, &str)] = &[
    ("amp", "&"),
    ("lt", "<"),
    ("gt", ">"),
    ("quot", "\""),
    ("apos", "'"),
    ("nbsp", "\u{a0}"),
    ("ndash", "–"),
    ("mdash", "—"),
    ("hellip", "…"),
    ("lsquo", "‘"),
    ("rsquo", "’"),
    ("ldquo", "“"),
    ("rdquo", "”"),
    ("laquo", "«"),
    ("raquo", "»"),
    ("copy", "©"),
    ("reg", "®"),
    ("trade", "™"),
    ("deg", "°"),
    ("middot", "·"),
    ("bull", "•"),
    ("times", "×"),
    ("divide", "÷"),
    ("minus", "−"),
    ("plusmn", "±"),
    ("micro", "µ"),
    ("para", "¶"),
    ("sect", "§"),
    ("frac12", "½"),
    ("frac14", "¼"),
    ("frac34", "¾"),
    ("prime", "′"),
    ("Prime", "″"),
    ("larr", "←"),
    ("rarr", "→"),
    ("harr", "↔"),
    ("uarr", "↑"),
    ("darr", "↓"),
    ("euro", "€"),
    ("pound", "£"),
    ("yen", "¥"),
    ("cent", "¢"),
    ("shy", "\u{ad}"),
    ("thinsp", "\u{2009}"),
    ("ensp", "\u{2002}"),
    ("emsp", "\u{2003}"),
    ("zwj", "\u{200d}"),
    ("zwnj", "\u{200c}"),
];

/// Text with character references decoded; unknown ones stay as written.
pub(super) fn unescape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find('&') {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        let end = rest[1..]
            .find(|c: char| !(c.is_ascii_alphanumeric() || c == '#'))
            .map_or(rest.len(), |e| e + 1);
        let name = &rest[1..end];
        let decoded = if let Some(number) = name.strip_prefix('#') {
            let value = match number.strip_prefix(['x', 'X']) {
                Some(hex) => u32::from_str_radix(hex, 16).ok(),
                None => number.parse().ok(),
            };
            value.map(|v| char::from_u32(v).unwrap_or('\u{fffd}').to_string())
        } else {
            ENTITIES
                .iter()
                .find(|(n, _)| *n == name)
                .map(|(_, v)| (*v).to_owned())
        };
        match decoded {
            Some(text) if end > 1 => {
                out.push_str(&text);
                rest = &rest[end..];
                rest = rest.strip_prefix(';').unwrap_or(rest);
            }
            _ => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

pub(super) enum Token<'a> {
    Start(String, Vec<(String, String)>, bool),
    End(String),
    Text(&'a str),
}
fn attributes(text: &str) -> Vec<(String, String)> {
    let mut out = vec![];
    let mut rest = text.trim_start_matches(|c: char| c.is_whitespace() || c == '/');
    while !rest.is_empty() {
        let end = rest
            .find(|c: char| c.is_whitespace() || c == '=' || c == '/' || c == '>')
            .unwrap_or(rest.len());
        let name = rest[..end].to_lowercase();
        rest = rest[end..].trim_start();
        let mut value = String::new();
        if let Some(after) = rest.strip_prefix('=') {
            let after = after.trim_start();
            let (raw, next) = match after.chars().next() {
                Some(q @ ('"' | '\'')) => match after[1..].find(q) {
                    Some(close) => (&after[1..close + 1], &after[close + 2..]),
                    None => (&after[1..], ""),
                },
                _ => {
                    let stop = after.find(char::is_whitespace).unwrap_or(after.len());
                    (&after[..stop], &after[stop..])
                }
            };
            value = unescape(raw);
            rest = next;
        }
        if !name.is_empty() {
            out.push((name, value));
        }
        rest = rest.trim_start_matches(|c: char| c.is_whitespace() || c == '/');
        if end == 0 && rest.starts_with(['=', '>']) {
            rest = &rest[1..];
        }
    }
    out
}
pub(super) fn tokens(html: &str) -> Vec<Token<'_>> {
    let mut out = vec![];
    let mut rest = html;
    while !rest.is_empty() {
        let Some(at) = rest.find('<') else {
            out.push(Token::Text(rest));
            break;
        };
        if at > 0 {
            out.push(Token::Text(&rest[..at]));
        }
        rest = &rest[at..];
        if let Some(comment) = rest.strip_prefix("<!--") {
            rest = comment.find("-->").map_or("", |e| &comment[e + 3..]);
            continue;
        }
        let is_tag = rest[1..]
            .chars()
            .next()
            .is_some_and(|c| c.is_ascii_alphabetic() || c == '/' || c == '!' || c == '?');
        if !is_tag {
            out.push(Token::Text(&rest[..1]));
            rest = &rest[1..];
            continue;
        }
        let close = rest.find('>').unwrap_or(rest.len());
        let inner = &rest[1..close];
        rest = rest.get(close + 1..).unwrap_or("");
        if inner.starts_with(['!', '?']) {
            continue;
        }
        if let Some(name) = inner.strip_prefix('/') {
            let name = name.split_whitespace().next().unwrap_or("").to_lowercase();
            out.push(Token::End(name));
            continue;
        }
        let end = inner
            .find(|c: char| c.is_whitespace() || c == '/')
            .unwrap_or(inner.len());
        let name = inner[..end].to_lowercase();
        let closed = inner.trim_end().ends_with('/');
        out.push(Token::Start(
            name.clone(),
            attributes(&inner[end..]),
            closed,
        ));
        if matches!(name.as_str(), "script" | "style") && !closed {
            let lower = rest.to_ascii_lowercase();
            let stop = lower.find(&format!("</{name}")).unwrap_or(rest.len());
            rest = &rest[stop..];
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tags_text_and_references_are_split_like_a_browser() {
        assert_eq!(
            unescape("a &amp; b &#x263A;&#65; &bogus; &"),
            "a & b ☺A &bogus; &"
        );
        let found =
            tokens("<P Class='x y' hidden>a<!-- c --><br/><script>if (a<b) {}</script>1 < 2</p>");
        let shown: Vec<String> = found
            .iter()
            .map(|t| match t {
                Token::Start(name, attrs, closed) => format!("<{name}{attrs:?}{closed}>"),
                Token::End(name) => format!("</{name}>"),
                Token::Text(text) => (*text).to_owned(),
            })
            .collect();
        assert_eq!(
            shown,
            [
                "<p[(\"class\", \"x y\"), (\"hidden\", \"\")]false>",
                "a",
                "<br[]true>",
                "<script[]false>",
                "</script>",
                "1 ",
                "<",
                " 2",
                "</p>",
            ]
        );
    }
}
