//! Building an outgoing message with optional attachments (the composing
//! half of the reference `mail_client.compose`): headers with RFC 2047
//! encoded words where needed, a plain-text body (7bit, or base64 when it is
//! not ASCII or has long lines), base64 attachments with RFC 2231 names, a
//! fresh Message-ID and `In-Reply-To`/`References` for replies. Pure.
use base64::{Engine, engine::general_purpose::STANDARD};

fn encode_word(text: &str) -> String {
    if text.is_ascii() {
        text.to_owned()
    } else {
        format!("=?utf-8?b?{}?=", STANDARD.encode(text))
    }
}
fn mime_type(name: &str) -> &'static str {
    let ext = name
        .rsplit('.')
        .next()
        .unwrap_or_default()
        .to_ascii_lowercase();
    match ext.as_str() {
        "pdf" => "application/pdf",
        "txt" => "text/plain",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "zip" => "application/zip",
        "docx" => "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
        "xlsx" => "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
        "pptx" => "application/vnd.openxmlformats-officedocument.presentationml.presentation",
        "odt" => "application/vnd.oasis.opendocument.text",
        "csv" => "text/csv",
        "html" | "htm" => "text/html",
        _ => "application/octet-stream",
    }
}
fn wrapped_base64(data: &[u8]) -> String {
    let encoded = STANDARD.encode(data);
    encoded
        .as_bytes()
        .chunks(76)
        .map(|c| String::from_utf8_lossy(c).into_owned())
        .collect::<Vec<_>>()
        .join("\r\n")
}
pub(super) struct Outgoing<'a> {
    pub from: &'a str,
    pub to: &'a [String],
    pub cc: &'a [String],
    pub subject: &'a str,
    pub body: &'a str,
    pub reply_id: &'a str,
    pub files: &'a [(String, Vec<u8>)],
}
/// The message's bytes and its Message-ID.
pub(super) fn compose(m: &Outgoing, random: &str) -> (Vec<u8>, String) {
    let domain = m
        .from
        .rsplit_once('@')
        .map_or("happy-bot.local", |(_, d)| d);
    let id = format!("<{random}@{domain}>");
    let mut head = vec![
        format!("From: {}", m.from),
        format!("To: {}", m.to.join(", ")),
    ];
    if !m.cc.is_empty() {
        head.push(format!("Cc: {}", m.cc.join(", ")));
    }
    head.push(format!("Subject: {}", encode_word(m.subject)));
    head.push(format!("Date: {}", chrono::Local::now().to_rfc2822()));
    head.push(format!("Message-ID: {id}"));
    if !m.reply_id.is_empty() {
        head.push(format!("In-Reply-To: {}", m.reply_id));
        head.push(format!("References: {}", m.reply_id));
    }
    head.push("MIME-Version: 1.0".into());
    let body = m.body.replace("\r\n", "\n").replace('\n', "\r\n");
    let plain = body.is_ascii() && body.split("\r\n").all(|l| l.len() < 998);
    let text_part = if plain {
        format!(
            "Content-Type: text/plain; charset=\"utf-8\"\r\nContent-Transfer-Encoding: 7bit\r\n\r\n{body}\r\n"
        )
    } else {
        format!(
            "Content-Type: text/plain; charset=\"utf-8\"\r\nContent-Transfer-Encoding: base64\r\n\r\n{}\r\n",
            wrapped_base64(body.as_bytes())
        )
    };
    let mut out = head.join("\r\n") + "\r\n";
    if m.files.is_empty() {
        out.push_str(&text_part);
    } else {
        let boundary = format!("=={random}==");
        out.push_str(&format!("Content-Type: multipart/mixed; boundary=\"{boundary}\"\r\n\r\n--{boundary}\r\n{text_part}"));
        for (name, data) in m.files {
            let shown = name.replace(['"', '\r', '\n'], "_");
            let param = if shown.is_ascii() {
                format!("filename=\"{shown}\"")
            } else {
                format!(
                    "filename*=utf-8''{}",
                    url::form_urlencoded::byte_serialize(shown.as_bytes())
                        .collect::<String>()
                        .replace('+', "%20")
                )
            };
            out.push_str(&format!(
                "--{boundary}\r\nContent-Type: {}\r\nContent-Transfer-Encoding: base64\r\nContent-Disposition: attachment; {param}\r\n\r\n{}\r\n",
                mime_type(name),
                wrapped_base64(data)
            ));
        }
        out.push_str(&format!("--{boundary}--\r\n"));
    }
    (out.into_bytes(), id)
}

#[cfg(test)]
mod tests {
    use super::super::mime::Part;
    use super::*;
    #[test]
    fn composes_with_attachments() {
        let files = vec![("a b.txt".to_owned(), b"hello".to_vec())];
        let (bytes, id) = compose(
            &Outgoing {
                from: "me@example.org",
                to: &["you@example.org".into()],
                cc: &[],
                subject: "Grüße",
                body: "Line\nTwo",
                reply_id: "<x@y>",
                files: &files,
            },
            "abc",
        );
        assert_eq!(id, "<abc@example.org>");
        let parsed = Part::parse(&bytes);
        assert_eq!(parsed.decoded("subject"), "Grüße");
        assert_eq!(parsed.header("in-reply-to"), Some("<x@y>"));
        assert_eq!(parsed.body_text(), "Line\r\nTwo");
        assert_eq!(parsed.files()[0].0.body, b"hello");
        assert_eq!(parsed.files()[0].0.filename().as_deref(), Some("a b.txt"));
    }
}
