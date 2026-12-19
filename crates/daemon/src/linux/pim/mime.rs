//! Reading and writing mail messages (RFC 5322 and MIME) for the mail tools
//! (the parsing and composing half of the reference `mail_client.py`, which
//! uses Python's `email` package).
//!
//! `Part::parse` reads a raw message into a tree: unfolded headers, the
//! content type and its parameters, the disposition and file name
//! (RFC 2231 `filename*` included) and the decoded body (base64 or
//! quoted-printable). Encoded words (RFC 2047) in headers are decoded for
//! UTF-8, US-ASCII and Latin-1 family charsets; other charsets are read as
//! UTF-8 with replacement. Multipart bodies split on their boundary; a
//! missing closing boundary marks the tree `damaged`, so the attachment
//! inventory can say it is incomplete. Nesting stops at `MAX_DEPTH`.
//! Composing is owned by `compose`. Pure functions.
use base64::{Engine, engine::general_purpose::STANDARD};

const MAX_DEPTH: usize = 12;

#[derive(Debug, Default)]
pub(super) struct Part {
    pub headers: Vec<(String, String)>,
    pub kind: String,
    pub params: Vec<(String, String)>,
    pub body: Vec<u8>,
    pub children: Vec<Part>,
    pub damaged: bool,
}
fn latin1(bytes: &[u8]) -> String {
    bytes.iter().map(|b| *b as char).collect()
}
pub(super) fn charset_text(bytes: &[u8], charset: &str) -> String {
    match charset.to_ascii_lowercase().as_str() {
        "iso-8859-1" | "latin1" | "latin-1" | "iso-8859-15" | "windows-1252" | "cp1252" => {
            latin1(bytes)
        }
        _ => String::from_utf8_lossy(bytes).into_owned(),
    }
}
fn quoted_printable(data: &[u8], header: bool) -> Vec<u8> {
    let mut out = Vec::with_capacity(data.len());
    let mut i = 0;
    while i < data.len() {
        match data[i] {
            b'=' if i + 2 < data.len() + 1
                && data.get(i + 1) == Some(&b'\r')
                && data.get(i + 2) == Some(&b'\n') =>
            {
                i += 3
            }
            b'=' if data.get(i + 1) == Some(&b'\n') => i += 2,
            b'=' if i + 2 < data.len() => {
                match u8::from_str_radix(
                    std::str::from_utf8(&data[i + 1..i + 3]).unwrap_or("zz"),
                    16,
                ) {
                    Ok(b) => {
                        out.push(b);
                        i += 3;
                    }
                    Err(_) => {
                        out.push(b'=');
                        i += 1;
                    }
                }
            }
            b'_' if header => {
                out.push(b' ');
                i += 1;
            }
            b => {
                out.push(b);
                i += 1;
            }
        }
    }
    out
}
fn base64_lenient(data: &[u8]) -> Vec<u8> {
    let clean: Vec<u8> = data
        .iter()
        .copied()
        .filter(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'/'))
        .collect();
    let mut padded = clean;
    while !padded.len().is_multiple_of(4) {
        padded.push(b'=');
    }
    STANDARD.decode(&padded).unwrap_or_default()
}
/// Decode RFC 2047 encoded words and unfold whitespace.
pub(super) fn decode_header(raw: &str) -> String {
    let mut out = String::new();
    let mut rest = raw;
    let mut last_encoded = false;
    while let Some(start) = rest.find("=?") {
        let (before, after) = rest.split_at(start);
        let word = after[2..].splitn(3, '?').collect::<Vec<_>>();
        let decoded = if word.len() == 3
            && let Some(end) = word[2].find("?=")
        {
            let (charset, encoding, text) = (word[0], word[1], &word[2][..end]);
            let bytes = match encoding.to_ascii_lowercase().as_str() {
                "b" => Some(base64_lenient(text.as_bytes())),
                "q" => Some(quoted_printable(text.as_bytes(), true)),
                _ => None,
            };
            bytes.map(|b| {
                (
                    charset_text(&b, charset.split('*').next().unwrap_or("")),
                    2 + word[0].len() + word[1].len() + 2 + end + 2,
                )
            })
        } else {
            None
        };
        match decoded {
            Some((text, used)) => {
                if !(last_encoded && before.trim().is_empty()) {
                    out.push_str(before);
                }
                out.push_str(&text);
                rest = &after[used..];
                last_encoded = true;
            }
            None => {
                out.push_str(before);
                out.push_str("=?");
                rest = &after[2..];
                last_encoded = false;
            }
        }
    }
    out.push_str(rest);
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}
fn split_params(value: &str) -> (String, Vec<(String, String)>) {
    let mut parts = Vec::new();
    let mut current = String::new();
    let mut quoted = false;
    for c in value.chars() {
        match c {
            '"' => {
                quoted = !quoted;
                current.push(c);
            }
            ';' if !quoted => parts.push(std::mem::take(&mut current)),
            _ => current.push(c),
        }
    }
    parts.push(current);
    let main = parts.remove(0).trim().to_ascii_lowercase();
    let params = parts
        .iter()
        .filter_map(|p| {
            let (k, v) = p.split_once('=')?;
            Some((
                k.trim().to_ascii_lowercase(),
                v.trim().trim_matches('"').to_owned(),
            ))
        })
        .collect();
    (main, params)
}
fn percent(text: &str) -> Vec<u8> {
    let b = text.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%'
            && let Some(v) = b
                .get(i + 1..i + 3)
                .and_then(|h| u8::from_str_radix(std::str::from_utf8(h).ok()?, 16).ok())
        {
            out.push(v);
            i += 3;
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    out
}
impl Part {
    pub fn parse(raw: &[u8]) -> Part {
        Self::parse_at(raw, 0, "text/plain")
    }
    fn parse_at(raw: &[u8], depth: usize, default: &str) -> Part {
        let split = raw
            .windows(4)
            .position(|w| w == b"\r\n\r\n")
            .map(|p| (p, p + 4))
            .or_else(|| {
                raw.windows(2)
                    .position(|w| w == b"\n\n")
                    .map(|p| (p, p + 2))
            });
        let (head, body) = match split {
            Some((h, b)) => (&raw[..h], &raw[b..]),
            None if raw.starts_with(b"\r\n") || raw.starts_with(b"\n") => (&raw[..0], raw),
            None => (raw, &raw[raw.len()..]),
        };
        let mut headers: Vec<(String, String)> = Vec::new();
        for line in String::from_utf8_lossy(head)
            .replace("\r\n", "\n")
            .split('\n')
        {
            if line.starts_with([' ', '\t']) {
                if let Some(last) = headers.last_mut() {
                    last.1.push(' ');
                    last.1.push_str(line.trim());
                }
            } else if let Some((k, v)) = line.split_once(':') {
                headers.push((k.trim().to_ascii_lowercase(), v.trim().to_owned()));
            }
        }
        let mut part = Part {
            headers,
            ..Default::default()
        };
        let (kind, params) = split_params(part.header("content-type").unwrap_or(default));
        part.kind = if kind.contains('/') {
            kind
        } else {
            "text/plain".into()
        };
        part.params = params;
        let encoding = part
            .header("content-transfer-encoding")
            .unwrap_or("")
            .trim()
            .to_ascii_lowercase();
        if part.kind.starts_with("multipart/") && depth < MAX_DEPTH {
            let boundary = part.param("boundary").unwrap_or_default().to_owned();
            if boundary.is_empty() {
                part.damaged = true;
                return part;
            }
            let child_default = if part.kind == "multipart/digest" {
                "message/rfc822"
            } else {
                "text/plain"
            };
            let marker = format!("--{boundary}");
            let text = body;
            let mut sections: Vec<&[u8]> = Vec::new();
            let mut start: Option<usize> = None;
            let mut closed = false;
            let mut i = 0;
            while i < text.len() {
                let line_end = text[i..]
                    .iter()
                    .position(|b| *b == b'\n')
                    .map_or(text.len(), |p| i + p + 1);
                let line = &text[i..line_end];
                let trimmed = line.strip_suffix(b"\n").unwrap_or(line);
                let trimmed = trimmed.strip_suffix(b"\r").unwrap_or(trimmed);
                if trimmed.starts_with(marker.as_bytes()) {
                    let tail = &trimmed[marker.len()..];
                    if let Some(s) = start {
                        let mut end = i;
                        if end > s && text[end - 1] == b'\n' {
                            end -= 1;
                            if end > s && text[end - 1] == b'\r' {
                                end -= 1;
                            }
                        }
                        sections.push(&text[s..end]);
                    }
                    if tail.starts_with(b"--") {
                        closed = true;
                        break;
                    }
                    start = Some(line_end);
                }
                i = line_end;
            }
            if !closed {
                part.damaged = true;
                if let Some(s) = start {
                    sections.push(&text[s..]);
                }
            }
            part.children = sections
                .iter()
                .map(|s| Self::parse_at(s, depth + 1, child_default))
                .collect();
            return part;
        }
        part.body = match encoding.as_str() {
            "base64" => base64_lenient(body),
            "quoted-printable" => quoted_printable(body, false),
            _ => body.to_vec(),
        };
        if part.kind == "message/rfc822" && depth < MAX_DEPTH {
            let inner = Self::parse_at(&part.body, depth + 1, "text/plain");
            part.children = vec![inner];
        }
        part
    }
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(k, _)| k == name)
            .map(|(_, v)| v.as_str())
    }
    pub fn decoded(&self, name: &str) -> String {
        self.header(name).map(decode_header).unwrap_or_default()
    }
    pub fn param(&self, name: &str) -> Option<&str> {
        self.params
            .iter()
            .find(|(k, _)| k == name)
            .map(|(_, v)| v.as_str())
    }
    fn disposition(&self) -> (String, Vec<(String, String)>) {
        self.header("content-disposition")
            .map(split_params)
            .unwrap_or_default()
    }
    pub fn filename(&self) -> Option<String> {
        let (_, params) = self.disposition();
        let lookup = |list: &[(String, String)], key: &str| {
            list.iter().find(|(k, _)| k == key).map(|(_, v)| v.clone())
        };
        if let Some(v) = lookup(&params, "filename*").or_else(|| lookup(&self.params, "name*")) {
            let mut pieces = v.splitn(3, '\'');
            let charset = pieces.next().unwrap_or("utf-8").to_owned();
            let _lang = pieces.next();
            return Some(charset_text(
                &percent(pieces.next().unwrap_or(&v)),
                &charset,
            ));
        }
        lookup(&params, "filename")
            .or_else(|| lookup(&self.params, "name"))
            .map(|v| decode_header(&v))
            .filter(|v| !v.is_empty())
    }
    pub fn is_attachment(&self) -> bool {
        self.disposition().0 == "attachment"
    }
    pub fn text(&self) -> String {
        charset_text(&self.body, self.param("charset").unwrap_or("utf-8"))
    }
    pub fn damaged(&self) -> bool {
        self.damaged || self.children.iter().any(Part::damaged)
    }
    fn walk<'a>(&'a self, out: &mut Vec<(&'a Part, &'a Part)>, parent: &'a Part) {
        out.push((self, parent));
        for c in &self.children {
            c.walk(out, self);
        }
    }
    /// The body text: the first plain part that is not a file, else HTML
    /// without its tags.
    pub fn body_text(&self) -> String {
        let mut all = vec![];
        self.walk(&mut all, self);
        let body = |kind: &str| {
            all.iter()
                .find(|(p, _)| p.kind == kind && !p.is_attachment() && p.filename().is_none())
                .map(|(p, _)| p.text())
        };
        if let Some(text) = body("text/plain") {
            return text;
        }
        body("text/html")
            .map(|h| strip_html(&h))
            .unwrap_or_default()
    }
    /// File parts in MIME order and whether each is inline.
    pub fn files(&self) -> Vec<(&Part, bool)> {
        let mut all = vec![];
        self.walk(&mut all, self);
        all.into_iter()
            .filter(|(p, parent)| {
                let main = p.kind.split('/').next().unwrap_or_default();
                p.children.is_empty()
                    && !p.kind.starts_with("multipart/")
                    && (p.is_attachment()
                        || p.filename().is_some()
                        || (parent.kind == "multipart/related"
                            && !std::ptr::eq(*p, &parent.children[0]))
                        || (parent.kind == "multipart/mixed"
                            && !std::ptr::eq(*p, &parent.children[0])
                            && main != "text")
                        || (std::ptr::eq(*p, self) && !matches!(main, "text" | "multipart")))
            })
            .map(|(p, parent)| {
                let inline = !p.is_attachment()
                    && (parent.kind == "multipart/related" || p.disposition().0 == "inline");
                (p, inline)
            })
            .collect()
    }
}
pub(super) fn strip_html(html: &str) -> String {
    let re = |p: &str| regex::Regex::new(p).unwrap();
    let text = re(r"(?is)<script.*?</script>|<style.*?</style>").replace_all(html, "");
    let text = re(r"(?i)<br\s*/?>|</p>|</div>|</tr>").replace_all(&text, "\n");
    let text = re(r"<[^>]+>").replace_all(&text, "");
    text.replace("&nbsp;", " ")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&amp;", "&")
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn headers_bodies_and_files() {
        assert_eq!(
            decode_header("=?UTF-8?B?SMOpbGxv?= =?utf-8?q?_w=C3=B6rld?="),
            "Héllo wörld"
        );
        assert_eq!(decode_header("=?iso-8859-1?q?caf=E9?= time"), "café time");
        let raw = b"Subject: =?utf-8?q?Trip?=\r\nContent-Type: multipart/mixed; boundary=\"b1\"\r\n\r\npre\r\n--b1\r\nContent-Type: multipart/alternative; boundary=b2\r\n\r\n--b2\r\nContent-Type: text/plain; charset=utf-8\r\nContent-Transfer-Encoding: quoted-printable\r\n\r\nSee=20you =E2=9C=93\r\n--b2\r\nContent-Type: text/html\r\n\r\n<p>x</p>\r\n--b2--\r\n--b1\r\nContent-Type: application/pdf; name=\"ticket.pdf\"\r\nContent-Disposition: attachment; filename*=utf-8''t%C3%A9.pdf\r\nContent-Transfer-Encoding: base64\r\n\r\nJVBERi0x\r\n--b1--\r\n";
        let m = Part::parse(raw);
        assert_eq!(m.decoded("subject"), "Trip");
        assert_eq!(m.body_text(), "See you ✓");
        let files = m.files();
        assert_eq!(files.len(), 1);
        assert_eq!(files[0].0.filename().as_deref(), Some("té.pdf"));
        assert_eq!(files[0].0.body, b"%PDF-1");
        assert!(!m.damaged());
        assert!(
            Part::parse(b"Content-Type: multipart/mixed; boundary=x\r\n\r\n--x\r\nhi").damaged()
        );
        assert_eq!(
            Part::parse(b"Content-Type: text/html\r\n\r\n<b>a</b><br>b &amp; c").body_text(),
            "a\nb & c"
        );
    }
}
