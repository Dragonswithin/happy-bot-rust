//! The mail tools: `list_mail` and `read_mail` (read), `draft_mail`
//! (change; approval every time when it uploads files) and `send_mail`
//! (danger: the user approves the exact message first), with the
//! reference's result text (`tools/pim_tools.py`).
//!
//! Offered while the account is set up and Local Only allows its servers
//! (`mail::allowed`); `draft_mail` and `send_mail` only when the account is
//! not read-only. Reading an attachment's text is limited to text parts in
//! this build: other files are listed with the status "not read by this
//! build" instead of the reference's document extraction and OCR.
use super::{
    super::api::{Fault, Result},
    mail,
    mime::Part,
};
use happy_bot_core::schema::{Config, Mail};
use serde_json::Value;

pub(in crate::linux) const NAMES: &[&str] = &["list_mail", "read_mail", "draft_mail", "send_mail"];
const MAX_TEXT: usize = 20_000;

pub(super) fn offered(c: &Config, name: &str) -> bool {
    let m = &c.pim.mail;
    NAMES.contains(&name)
        && mail::ready(m)
        && mail::allowed(c.agent.local_only, m)
        && !(m.read_only && matches!(name, "draft_mail" | "send_mail"))
}
/// `draft_mail` uploads its attachments to the server, so it asks first.
pub(super) fn danger(name: &str, a: &Value) -> bool {
    name == "draft_mail" && a["attachments"].as_array().is_some_and(|l| !l.is_empty())
}
fn reference(uid: &str, subject: &str, sender: &str, sent: &str, files: bool) -> String {
    let mut lines = vec![
        format!(
            "Subject: {}",
            if subject.is_empty() {
                "(no subject)"
            } else {
                subject
            }
        ),
        format!(
            "From: {}",
            if sender.is_empty() {
                "(sender missing)"
            } else {
                sender
            }
        ),
        format!(
            "Email sent: {}",
            if sent.is_empty() {
                "(date header missing)"
            } else {
                sent
            }
        ),
        "In your mail app, find this email by its subject, sender and sent date.".into(),
        format!("Mailbox message ID: {uid} (internal lookup for Happy Bot)"),
    ];
    if files {
        lines.push("Storage: mailbox attachment; no local copy was saved.".into());
        lines.push(
            "To view the original, open this email and choose its attachment by name.".into(),
        );
    }
    lines.join("\n")
}
async fn list(m: &Mail, a: &Value) -> Result<String> {
    if a.as_object().is_some_and(|o| {
        o.keys()
            .any(|k| !matches!(k.as_str(), "query" | "words" | "unread" | "limit"))
    }) {
        return Err(Fault::invalid(
            "To search mail, pass the search text as query. Omit it to list the inbox.",
        ));
    }
    let mut queries = std::collections::BTreeSet::new();
    for key in ["query", "words"] {
        match &a[key] {
            Value::Null => (),
            Value::String(s) if !s.trim().is_empty() => {
                queries.insert(s.trim().to_owned());
            }
            Value::String(_) => (),
            _ => return Err(Fault::invalid("The mail search query must be text.")),
        }
    }
    if queries.len() > 1 {
        return Err(Fault::invalid("Give one mail search query."));
    }
    let query = queries.into_iter().next().unwrap_or_default();
    let unread = match &a["unread"] {
        Value::Null => false,
        Value::Bool(b) => *b,
        _ => return Err(Fault::invalid("Use true or false for the unread filter.")),
    };
    let limit = match &a["limit"] {
        Value::Null => 10,
        v => v
            .as_u64()
            .filter(|n| (1..=mail::MAX_LIST as u64).contains(n))
            .ok_or_else(|| Fault::invalid(format!("limit must be from 1 to {}", mail::MAX_LIST)))?
            as usize,
    };
    let found = mail::messages(m, &query, unread, limit).await?;
    let hint = "Only unread messages were searched. For a general lookup, omit unread to include messages the user has already opened.";
    if found.is_empty() {
        return Ok(if unread {
            format!(
                "{} {hint}",
                if query.is_empty() {
                    "There are no unread messages in the inbox."
                } else {
                    "No unread messages matched the search."
                }
            )
        } else if !query.is_empty() {
            "No matches for these terms together. Retry with just the most distinctive name or place.".into()
        } else {
            "The inbox is empty.".into()
        });
    }
    let mut rows = vec!["In your mail app, search for the subject and match the sender and sent date. Happy Bot uses the lookup references below for further reads.".to_owned()];
    if unread {
        rows.push(hint.into());
    }
    for (i, item) in found.iter().enumerate() {
        let s = |k: &str| item[k].as_str().unwrap_or_default().to_owned();
        let or = |v: String, d: &str| if v.is_empty() { d.to_owned() } else { v };
        rows.push(format!(
            "Match {n}{u}\nSubject: {}\nFrom: {}\nEmail sent: {}\nHappy Bot lookup for match {n}: [id {}]",
            or(s("subject"), "(no subject)"),
            or(s("from"), "(sender missing)"),
            or(s("date"), "(date header missing)"),
            s("uid"),
            n = i + 1,
            u = if item["unread"] == true { " (unread)" } else { "" },
        ));
    }
    Ok(rows.join("\n\n"))
}
fn label(p: &Part, i: usize) -> String {
    let name = p.filename().unwrap_or_else(|| "unnamed file".into());
    format!(
        "Attachment {i}: {}",
        name.split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
            .chars()
            .take(200)
            .collect::<String>()
    )
}
async fn read(m: &Mail, a: &Value) -> Result<String> {
    let uid = a["id"].as_str().unwrap_or_default();
    let message = mail::fetch(m, uid).await?;
    let files = message.files();
    let (subject, sender, sent) = (
        message.decoded("subject"),
        message.decoded("from"),
        message.decoded("date"),
    );
    if a.get("attachment").is_some() || a.get("offset").is_some() {
        let index = a["attachment"].as_u64().filter(|n| *n >= 1);
        let offset = a["offset"].as_u64().unwrap_or(0);
        let (Some(index), true) = (index, offset <= 5_000_000) else {
            return Err(Fault::invalid(
                "Give a positive attachment number and a character offset from 0 to 5000000.",
            ));
        };
        if files.is_empty() {
            return Err(Fault::invalid(if message.damaged() {
                "Cannot verify this message's attachments because its MIME structure is incomplete."
            } else {
                "This message has no attachments."
            }));
        }
        let (part, _) = files.get(index as usize - 1).ok_or_else(|| {
            Fault::invalid("That attachment number does not exist in this message.")
        })?;
        let source = reference(uid, &subject, &sender, &sent, true);
        if !part.kind.starts_with("text/") {
            return Ok(format!(
                "{source}\n\n{} (not read by this build)",
                label(part, index as usize)
            ));
        }
        let text: Vec<char> = part.text().chars().collect();
        let start = (offset as usize).min(text.len());
        let end = (start + 6000).min(text.len());
        let excerpt: String = text[start..end].iter().collect();
        let more = if text.len() > end {
            format!("\nHappy Bot can continue with attachment {index}, offset {end}.")
        } else {
            String::new()
        };
        return Ok(format!(
            "{source}\n\n{}\n{}{more}",
            label(part, index as usize),
            if excerpt.is_empty() {
                "(end of attachment)"
            } else {
                &excerpt
            }
        ));
    }
    let mut inventory: Vec<String> = vec![];
    let mut previews: Vec<String> = vec![];
    let inline_count = files.iter().filter(|(_, i)| *i).count();
    for (i, (part, inline)) in files.iter().enumerate() {
        let n = i + 1;
        let status = if part.kind.starts_with("text/") && previews.len() < 3 {
            let excerpt: String = part.text().chars().take(2400).collect();
            previews.push(format!("{}\n{}", label(part, n), excerpt));
            "text extracted"
        } else {
            "not read by this build"
        };
        inventory.push(format!(
            "{} ({}{}, {status})",
            label(part, n),
            if *inline { "inline, " } else { "" },
            part.kind
        ));
    }
    let listing = if message.damaged() {
        [
            vec![
                "Attachment inventory incomplete. The message's MIME structure is damaged."
                    .to_owned(),
                format!("Files identified: {}", files.len()),
            ],
            inventory,
        ]
        .concat()
        .join("\n")
    } else if !files.is_empty() {
        let mut head = format!("Attachments: {}", files.len() - inline_count);
        if inline_count > 0 {
            head.push_str(&format!("\nInline files: {inline_count}"));
        }
        [vec![head], inventory].concat().join("\n")
    } else {
        "Attachments: none. No files are attached to this message.".into()
    };
    let text = message.body_text();
    let collapsed = regex::Regex::new(r"\n{3,}")
        .unwrap()
        .replace_all(&text, "\n\n")
        .trim()
        .chars()
        .take(MAX_TEXT)
        .collect::<String>();
    let cc = message.decoded("cc");
    let headers = format!(
        "To: {}{}",
        message.decoded("to"),
        if cc.is_empty() {
            String::new()
        } else {
            format!("\nCc: {cc}")
        }
    );
    let mut parts = vec![
        format!(
            "{listing}\n\n{}",
            reference(uid, &subject, &sender, &sent, !files.is_empty())
        ),
        headers,
    ];
    parts.extend(previews);
    parts.push(format!("Message body:\n{collapsed}"));
    Ok(parts.join("\n\n"))
}
fn addresses(v: &Value, name: &str) -> Result<Vec<String>> {
    let items: Vec<&Value> = match v {
        Value::Array(a) => a.iter().collect(),
        Value::Null => vec![],
        Value::String(s) if s.is_empty() => vec![],
        other => vec![other],
    };
    items
        .into_iter()
        .map(|i| {
            i.as_str()
                .filter(|s| s.contains('@') && !s.contains('\n'))
                .map(|s| s.trim().to_owned())
        })
        .collect::<Option<Vec<_>>>()
        .ok_or_else(|| Fault::invalid(format!("{name} must be email addresses")))
}
async fn message(m: &Mail, a: &Value) -> Result<(Vec<String>, String, Vec<u8>, Vec<String>)> {
    if m.read_only {
        return Err(Fault::invalid("This mail account is set to read-only."));
    }
    let reply = match a["reply_to"].as_str().filter(|s| !s.is_empty()) {
        Some(id) => Some(mail::fetch(m, id).await?),
        None => None,
    };
    let mut to = addresses(&a["to"], "to")?;
    if to.is_empty()
        && let Some(r) = &reply
    {
        to.push(r.decoded("from"));
    }
    if to.is_empty() {
        return Err(Fault::invalid("say whom the message is to"));
    }
    let subject = match a["subject"].as_str().filter(|s| !s.is_empty()) {
        Some(s) => s.to_owned(),
        None => reply.as_ref().map_or(String::new(), |r| {
            format!("Re: {}", r.decoded("subject").trim_start_matches("Re: "))
        }),
    };
    let body = a["text"].as_str().unwrap_or_default();
    if body.trim().is_empty() {
        return Err(Fault::invalid("the message needs some text"));
    }
    let paths: Vec<String> = match &a["attachments"] {
        Value::Null => vec![],
        Value::Array(l) if l.len() <= 20 => l
            .iter()
            .map(|v| v.as_str().map(str::to_owned))
            .collect::<Option<_>>()
            .ok_or_else(|| Fault::invalid("'attachments' must be a list of up to 20 file paths"))?,
        _ => {
            return Err(Fault::invalid(
                "'attachments' must be a list of up to 20 file paths",
            ));
        }
    };
    let files = mail::files(&paths)?;
    let cc = addresses(&a["cc"], "cc")?;
    let reply_id = reply
        .as_ref()
        .map(|r| r.decoded("message-id"))
        .unwrap_or_default();
    let bytes = mail::compose(m, &to, &cc, &subject, body, &reply_id, &files)?;
    let mut recipients = to.clone();
    recipients.extend(cc);
    let names = files.into_iter().map(|(n, _)| n).collect();
    Ok((recipients, subject, bytes, names))
}
pub(super) async fn run(c: &Config, name: &str, a: &Value) -> Result<String> {
    let m = &c.pim.mail;
    if !mail::allowed(c.agent.local_only, m) {
        return Err(Fault::new(
            "local_only",
            "Local Only blocks this mail server.",
        ));
    }
    match name {
        "list_mail" => list(m, a).await,
        "read_mail" => read(m, a).await,
        "draft_mail" => {
            let (recipients, subject, bytes, names) = message(m, a).await?;
            let folder = mail::draft(m, &bytes).await?;
            let to = addresses(&a["to"], "to")?.join(", ");
            let to = if to.is_empty() {
                recipients.first().cloned().unwrap_or_default()
            } else {
                to
            };
            let mut text = format!(
                "Saved a draft to {to} in {folder}: {subject}\n\n{}",
                a["text"].as_str().unwrap_or_default()
            );
            if !names.is_empty() {
                text.push_str(&format!("\n\nAttached: {}", names.join(", ")));
            }
            Ok(text)
        }
        _ => {
            let (recipients, subject, bytes, _) = message(m, a).await?;
            let result = mail::send(m, &recipients, &bytes).await?;
            let to = addresses(&a["to"], "to")?.join(", ");
            let to = if to.is_empty() {
                recipients.first().cloned().unwrap_or_default()
            } else {
                to
            };
            Ok(format!("{result} To {to}: {subject}"))
        }
    }
}
