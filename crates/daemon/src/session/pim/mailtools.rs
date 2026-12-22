//! The mail tools: `list_mail` and `read_mail` (read), `draft_mail`
//! (change; approval every time when it uploads files) and `send_mail`
//! (danger: the user approves the exact message first), with the
//! reference's result text (`tools/pim_tools.py`).
//!
//! Offered while the account is set up and Local Only allows its servers
//! (`mail::allowed`); `draft_mail` and `send_mail` only when the account is
//! not read-only. `read_mail` lists every file of the message with its
//! reading status and previews the text of up to three (attachments before
//! inline files, without OCR); with `attachment` and `offset` it reads 6000
//! characters of one file, with OCR (`mailfiles`).
use super::{
    super::api::{Fault, Result},
    mail, mailfiles,
    mailfiles::label,
};
use happy_bot_core::schema::{Config, Mail};
use serde_json::Value;

pub(in crate::session) const NAMES: &[&str] =
    &["list_mail", "read_mail", "draft_mail", "send_mail"];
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
        let index = index as usize;
        let (status, excerpt) =
            mailfiles::excerpt(part, index, offset as usize, 6000, true, true).await;
        return Ok(if excerpt.is_empty() {
            format!(
                "{source}\n\n{} ({})",
                label(part, index),
                mailfiles::hint(status, index)
            )
        } else {
            format!("{source}\n\n{excerpt}")
        });
    }
    let mut inventory: Vec<String> = vec![];
    let mut previews: Vec<String> = vec![];
    let inline_count = files.iter().filter(|(_, i)| *i).count();
    // Signature pictures keep their numbers but do not crowd a document out
    // of the three automatic previews.
    let mut order: Vec<usize> = (0..files.len()).collect();
    order.sort_by_key(|i| files[*i].1);
    order.truncate(3);
    for (i, (part, inline)) in files.iter().enumerate() {
        let n = i + 1;
        let (status, excerpt) =
            mailfiles::excerpt(part, n, 0, 2400, false, order.contains(&i)).await;
        inventory.push(format!(
            "{} ({}{}, {})",
            label(part, n),
            if *inline { "inline, " } else { "" },
            part.kind,
            mailfiles::hint(status, n)
        ));
        if !excerpt.is_empty() {
            previews.push(excerpt);
        }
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
/// Split basic mailbox lists, preserving commas inside quoted display names.
/// Refuse ambiguous addresses instead of guessing what the sender intended.
fn mailboxes(raw: &str, name: &str) -> Result<Vec<String>> {
    let invalid = || Fault::invalid(format!("Give a valid email address for {name}."));
    let mut out = Vec::new();
    let mut start = 0;
    let (mut quoted, mut escape) = (false, false);
    for (i, c) in raw.char_indices().chain([(raw.len(), ',')]) {
        if c.is_control() {
            return Err(invalid());
        }
        if escape {
            escape = false;
        } else if c == '\\' && quoted {
            escape = true;
        } else if c == '"' {
            quoted = !quoted;
        } else if c == ',' && !quoted {
            let mailbox = raw[start..i].trim();
            let bare = mail::bare(mailbox);
            if mailbox.contains(['<', '>'])
                && (!mailbox.ends_with('>')
                    || mailbox.matches('<').count() != 1
                    || mailbox.matches('>').count() != 1)
            {
                return Err(invalid());
            }
            if !bare.split_once('@').is_some_and(|(user, host)| {
                !user.is_empty() && !host.is_empty() && !host.contains('@')
            }) || bare.contains(['<', '>', ',', ';', '"'])
                || bare.contains(char::is_whitespace)
            {
                return Err(invalid());
            }
            out.push(mailbox.to_owned());
            start = i + 1;
        }
    }
    if quoted || out.is_empty() {
        return Err(invalid());
    }
    Ok(out)
}
fn addresses(v: &Value, name: &str) -> Result<Vec<String>> {
    let items = match v {
        Value::Array(a) => a.as_slice(),
        Value::Null => return Ok(vec![]),
        Value::String(s) if s.is_empty() => return Ok(vec![]),
        other => std::slice::from_ref(other),
    };
    let mut out = Vec::new();
    for item in items {
        out.extend(mailboxes(item.as_str().unwrap_or_default(), name)?);
    }
    Ok(out)
}

/// The bytes, envelope and destination account are fixed before asking.
/// Never look up the reply or re-read an attachment after confirmation.
pub(in crate::session) struct PreparedMail {
    account: Mail,
    to: Vec<String>,
    cc: Vec<String>,
    subject: String,
    bytes: Vec<u8>,
    names: Vec<String>,
    draft: bool,
}
impl PreparedMail {
    pub(in crate::session) fn approval(&self) -> (String, String) {
        let addresses = |list: &[String]| {
            list.iter()
                .map(|s| mail::bare(s))
                .collect::<Vec<_>>()
                .join(", ")
        };
        let to = addresses(&self.to);
        let cc = addresses(&self.cc);
        let action = if self.draft {
            "Save draft"
        } else {
            "Send mail"
        };
        let reason = if self.draft {
            "will save the following draft."
        } else {
            "will send the following message."
        };
        let from = mail::bare(mail::sender(&self.account));
        let subject = if self.subject.is_empty() {
            "(no subject)"
        } else {
            &self.subject
        };
        (
            format!("{action} to {to}"),
            format!("{reason}\nFrom: {from}\nTo: {to}\nCc: {cc}\nSubject: {subject}"),
        )
    }
    pub(in crate::session) async fn deliver(self, c: &Config, a: &Value) -> Result<String> {
        let m = &c.pim.mail;
        if *m != self.account || !mail::allowed(c.agent.local_only, m) || m.read_only {
            return Err(Fault::new(
                "conflict",
                "The mail account changed. Review the message and try again.",
            ));
        }
        let to = self.to.join(", ");
        let subject = self.subject;
        if self.draft {
            let folder = mail::draft(m, &self.bytes).await?;
            let mut text = format!(
                "Saved a draft to {to} in {folder}: {subject}\n\n{}",
                a["text"].as_str().unwrap_or_default()
            );
            if !self.names.is_empty() {
                text.push_str(&format!("\n\nAttached: {}", self.names.join(", ")));
            }
            Ok(text)
        } else {
            let mut recipients = self.to;
            recipients.extend(self.cc);
            let result = mail::send(m, &recipients, &self.bytes).await?;
            Ok(format!("{result} To {to}: {subject}"))
        }
    }
}

pub(in crate::session) async fn prepare_mail(
    c: &Config,
    name: &str,
    a: &Value,
) -> Result<Option<PreparedMail>> {
    if !matches!(name, "draft_mail" | "send_mail") {
        return Ok(None);
    }
    if !offered(c, name) {
        return Err(Fault::invalid(
            "This mail account cannot be used to write messages.",
        ));
    }
    let m = &c.pim.mail;
    if mailboxes(mail::sender(m), "From")?.len() != 1 {
        return Err(Fault::invalid("Choose one sender address."));
    }
    let reply = match a["reply_to"].as_str().filter(|s| !s.is_empty()) {
        Some(id) => Some(mail::fetch(m, id).await?),
        None => None,
    };
    let mut to = addresses(&a["to"], "to")?;
    if to.is_empty()
        && let Some(r) = &reply
    {
        let field = if r.header("reply-to").is_some() {
            "reply-to"
        } else {
            "from"
        };
        to = mailboxes(&r.decoded(field), field)?;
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
    let cc = addresses(&a["cc"], "cc")?;
    let reply_id = reply
        .as_ref()
        .map(|r| r.decoded("message-id"))
        .unwrap_or_default();
    if subject.contains(['\r', '\n', '\0']) || reply_id.contains(['\r', '\n', '\0']) {
        return Err(Fault::invalid(
            "The subject and reply reference must each fit on one line.",
        ));
    }
    let account = m.clone();
    let body = body.to_owned();
    let draft = name == "draft_mail";
    crate::session::api::blocking(move || {
        let files = mail::files(&paths)?;
        let bytes = mail::compose(&account, &to, &cc, &subject, &body, &reply_id, &files)?;
        Ok(Some(PreparedMail {
            account,
            to,
            cc,
            subject,
            bytes,
            draft,
            names: files.into_iter().map(|(n, _)| n).collect(),
        }))
    })
    .await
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
        _ => Err(Fault::invalid(
            "This mail action requires a prepared message.",
        )),
    }
}
