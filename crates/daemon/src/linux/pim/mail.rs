//! The user's mail account: the `/pim/mail*` setup routes and the mailbox
//! operations behind the mail tools (reference `pim_routes.py` mail part and
//! `mail_client.py`).
//!
//! Routes (errors are `400 {"ok":false,"error"}` like the reference):
//! - `POST /pim/mail/guess {address}`: server settings published by the
//!   domain (Thunderbird autoconfig over HTTPS, skipped under Local Only),
//!   else the usual `imap.`/`smtp.` names; Gmail is known.
//! - `POST /pim/mail/check` and `POST /pim/mail`: log in to both servers
//!   (only IMAP when read-only), then for the second save `pim.mail`. A
//!   missing or null password keeps the saved one while the incoming server
//!   and user are unchanged.
//!
//! Operations open one connection each (`imap`, `smtp`, through `wire`,
//! which encrypts every connection with TLS or STARTTLS). Listing and
//! reading use `BODY.PEEK` and never mark mail as read. Gmail searches use
//! All Mail with `X-GM-RAW`. A sent message is kept in the Sent folder when
//! there is one. Attachments must be regular files outside Happy Bot's
//! private folders, at most `MAX_ATTACHMENT_BYTES` together.
use super::{
    super::{
        Session,
        api::{Fault, Input, Result},
        attachments, network,
    },
    compose,
    imap::{Arg, Imap},
    mime::Part,
    smtp::Smtp,
};
use happy_bot_core::{Settings, schema::Mail};
use regex::Regex;
use serde_json::{Value, json};
use std::{sync::LazyLock, time::Duration};

pub(super) const MAX_LIST: usize = 50;
pub(super) const MAX_ATTACHMENT_BYTES: u64 = 20 * 1024 * 1024;
const FIELDS: [&str; 10] = [
    "address",
    "imap_host",
    "imap_port",
    "imap_security",
    "smtp_host",
    "smtp_port",
    "smtp_security",
    "user",
    "drafts_folder",
    "read_only",
];

pub(super) fn ready(m: &Mail) -> bool {
    !m.imap_host.is_empty() && !m.user.is_empty()
}
/// Local Only lets mail through only to a server on this computer, as for
/// the calendar account.
pub(super) fn allowed(local_only: bool, m: &Mail) -> bool {
    let local = |h: &str| {
        h == "localhost"
            || h.parse::<std::net::IpAddr>()
                .is_ok_and(|ip| ip.is_loopback())
    };
    !local_only || (local(&m.imap_host) && (m.smtp_host.is_empty() || local(&m.smtp_host)))
}
fn account(saved: &Mail, r: &Input) -> Result<Mail> {
    let mut raw = json!(saved);
    for key in FIELDS {
        if let Some(v) = r.body.get(key).filter(|v| !v.is_null()) {
            raw[key] = v.clone();
        }
    }
    let same = r.body["imap_host"] == json!(saved.imap_host) && r.body["user"] == json!(saved.user);
    raw["password"] = match r.body["password"].as_str() {
        Some(p) if !p.is_empty() => p.into(),
        _ if same => saved.password.clone().into(),
        _ => "".into(),
    };
    let doc = json!({"pim":{"mail":raw}});
    let parsed = Settings::parse(doc.to_string().as_bytes(), &super::super::platform::home())
        .map_err(Fault::invalid)?;
    let mail = parsed.value.pim.mail;
    if mail.smtp_host.is_empty() && !mail.read_only {
        return Err(Fault::invalid(
            "Give the outgoing mail server to enable sending.",
        ));
    }
    if mail.imap_host.is_empty() || mail.user.is_empty() || mail.password.is_empty() {
        return Err(Fault::invalid(
            "Give the incoming mail server, your user name and password.",
        ));
    }
    Ok(mail)
}
fn autoconfig(xml: &str, address: &str) -> Option<Value> {
    let doc = roxmltree::Document::parse(xml).ok()?;
    let find = |tag: &str, kind: &str| {
        doc.descendants()
            .find(|n| n.has_tag_name(tag) && n.attribute("type") == Some(kind))
    };
    let (imap, smtp) = (
        find("incomingServer", "imap")?,
        find("outgoingServer", "smtp")?,
    );
    let text = |n: roxmltree::Node, tag: &str| {
        n.children()
            .find(|c| c.has_tag_name(tag))
            .and_then(|c| c.text())
            .unwrap_or_default()
            .trim()
            .to_owned()
    };
    let security = |n| {
        if text(n, "socketType").eq_ignore_ascii_case("SSL") {
            "ssl"
        } else {
            "starttls"
        }
    };
    let (local, domain) = address.split_once('@').unwrap_or((address, ""));
    let user = match text(imap, "username") {
        u if u.is_empty() => address.to_owned(),
        u => u
            .replace("%EMAILADDRESS%", address)
            .replace("%EMAILLOCALPART%", local)
            .replace("%EMAILDOMAIN%", domain),
    };
    let port = |n, d: i64| text(n, "port").parse().unwrap_or(d);
    Some(
        json!({"imap_host":text(imap,"hostname"),"imap_port":port(imap,993),"imap_security":security(imap),
        "smtp_host":text(smtp,"hostname"),"smtp_port":port(smtp,465),"smtp_security":security(smtp),"user":user}),
    )
}
async fn guess(address: &str, local_only: bool) -> Result {
    static DOMAIN: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"^[a-z0-9.-]+\.[a-z]{2,}$").unwrap());
    let domain = address
        .rsplit('@')
        .next()
        .unwrap_or_default()
        .trim()
        .to_lowercase();
    if !DOMAIN.is_match(&domain) {
        return Err(Fault::invalid("That is not an email address."));
    }
    if matches!(domain.as_str(), "gmail.com" | "googlemail.com") {
        return Ok(
            json!({"imap_host":"imap.gmail.com","imap_port":993,"imap_security":"ssl","smtp_host":"smtp.gmail.com","smtp_port":465,"smtp_security":"ssl","user":address,"found":"gmail"}),
        );
    }
    if !local_only {
        let query: String = url::form_urlencoded::byte_serialize(address.as_bytes()).collect();
        for url in [
            format!("https://autoconfig.{domain}/mail/config-v1.1.xml?emailaddress={query}"),
            format!(
                "https://{domain}/.well-known/autoconfig/mail/config-v1.1.xml?emailaddress={query}"
            ),
        ] {
            let Ok(endpoint) = network::endpoint(&url) else {
                continue;
            };
            let Ok(client) = network::client(&endpoint, Duration::from_secs(10)) else {
                continue;
            };
            let Ok(resp) = client
                .get(endpoint)
                .header("User-Agent", "Happy Bot")
                .send()
                .await
            else {
                continue;
            };
            if let Ok(bytes) = network::read(resp, 200_000).await
                && let Some(mut found) = autoconfig(&String::from_utf8_lossy(&bytes), address)
            {
                found["found"] = "published".into();
                return Ok(found);
            }
        }
    }
    Ok(
        json!({"imap_host":format!("imap.{domain}"),"imap_port":993,"imap_security":"ssl","smtp_host":format!("smtp.{domain}"),"smtp_port":465,"smtp_security":"ssl","user":address,"found":"guessed"}),
    )
}
/// Log in to both servers and out; a sentence for the page.
pub(super) async fn check(m: &Mail) -> Result<String> {
    let mut box_ = Imap::open(m).await?;
    let opened = box_.select("INBOX").await;
    box_.logout().await;
    opened.map_err(|_| Fault::invalid("The incoming mail server would not open the inbox."))?;
    if m.read_only {
        return Ok("Happy Bot opened the inbox in read-only mode.".into());
    }
    Smtp::open(m).await?.quit().await;
    Ok("Both mail servers accepted the login.".into())
}
/// `/pim/mail/guess`, `/pim/mail/check` and `/pim/mail`.
pub(super) async fn route(s: &Session, r: &Input) -> Result<Option<Value>> {
    let settings = s.settings();
    let c = &settings.value;
    let bad = |e: Fault| Fault::invalid(e.message);
    match r.path.as_str() {
        "/pim/mail/guess" => {
            let mut found = guess(r.arg("address"), c.agent.local_only)
                .await
                .map_err(bad)?;
            found["ok"] = true.into();
            Ok(Some(found))
        }
        "/pim/mail/check" => {
            let m = account(&c.pim.mail, r)?;
            if !allowed(c.agent.local_only, &m) {
                return Err(Fault::invalid("Local Only blocks this mail server."));
            }
            Ok(Some(
                json!({"ok":true,"message":check(&m).await.map_err(bad)?}),
            ))
        }
        _ => {
            let m = account(&c.pim.mail, r)?;
            if !allowed(c.agent.local_only, &m) {
                return Err(Fault::invalid("Local Only blocks this mail server."));
            }
            check(&m).await.map_err(bad)?;
            s.profile()
                .change(|v| {
                    v["pim"]["mail"] = json!(m);
                    v["pim"]["mail"]["password"] = m.password.clone().into();
                    Ok(())
                })
                .map_err(bad)?;
            Ok(None)
        }
    }
}

async fn select_mail(b: &mut Imap, all_mail: bool) -> Result<()> {
    let folder = if all_mail {
        let name = b.folder("\\All", "").await?;
        if name.is_empty() {
            return Err(Fault::invalid(
                "Gmail's All Mail folder is unavailable through IMAP.",
            ));
        }
        name
    } else {
        "INBOX".into()
    };
    b.select(&folder).await
}
fn header_of(p: &Part, name: &str) -> String {
    p.decoded(name)
}
/// Newest first: `{"uid","from","to","subject","date","unread"}`.
pub(super) async fn messages(
    m: &Mail,
    words: &str,
    unread: bool,
    limit: usize,
) -> Result<Vec<Value>> {
    let mut b = Imap::open(m).await?;
    let result = async {
        let query = words.chars().take(200).collect::<String>().split_whitespace().collect::<Vec<_>>().join(" ");
        let all_mail = !query.is_empty() && super::imap::gmail(m, "imap");
        select_mail(&mut b, all_mail).await?;
        let mut args: Vec<String> = vec![];
        if !query.is_ascii() {
            args.extend(["CHARSET".into(), "UTF-8".into()]);
        }
        args.push(if unread { "UNSEEN" } else { "ALL" }.into());
        let mut texts: Vec<String> = vec![];
        if all_mail {
            args.push("X-GM-RAW".into());
            texts.push(query.clone());
        } else {
            for term in query.split_whitespace() {
                args.push("TEXT".into());
                texts.push(term.into());
            }
        }
        let mut list: Vec<Arg> = vec![Arg::Atom("SEARCH")];
        let mut t = texts.iter();
        for a in &args {
            list.push(Arg::Atom(a));
            if a == "TEXT" || a == "X-GM-RAW" {
                list.push(Arg::Text(t.next().map_or("", String::as_str)));
            }
        }
        let found = b.command("UID", &list).await.map_err(|_| Fault::invalid("The mail server could not complete the search."))?;
        let uids: Vec<String> = found
            .iter()
            .filter_map(|u| u.text.strip_prefix("* SEARCH"))
            .flat_map(|t| t.split_whitespace().map(str::to_owned))
            .collect();
        let mut listed = vec![];
        for uid in uids.iter().rev().take(limit.clamp(1, MAX_LIST)) {
            let data = b.command("UID", &[Arg::Atom("FETCH"), Arg::Atom(uid), Arg::Atom("(FLAGS BODY.PEEK[HEADER.FIELDS (FROM TO SUBJECT DATE)])")]).await?;
            let header = data.iter().find_map(|d| d.literals.first()).cloned().unwrap_or_default();
            let flags: String = data.iter().map(|d| d.text.as_str()).collect();
            let p = Part::parse(&header);
            listed.push(json!({"uid":format!("{}{uid}", if all_mail { "all:" } else { "" }),"from":header_of(&p,"from"),
                "to":header_of(&p,"to"),"subject":header_of(&p,"subject"),"date":header_of(&p,"date"),
                "unread":!flags.contains("\\Seen")}));
        }
        Ok(listed)
    }
    .await;
    b.logout().await;
    result
}
/// The raw message for a `list_mail` id.
pub(super) async fn fetch(m: &Mail, uid: &str) -> Result<Part> {
    let all_mail = uid.starts_with("all:");
    let number = uid.trim_start_matches("all:");
    if number.is_empty() || number.starts_with('0') || !number.bytes().all(|b| b.is_ascii_digit()) {
        return Err(Fault::invalid(
            "The message reference is invalid. Search for the email again.",
        ));
    }
    let mut b = Imap::open(m).await?;
    let result = async {
        select_mail(&mut b, all_mail).await?;
        let data = b
            .command(
                "UID",
                &[
                    Arg::Atom("FETCH"),
                    Arg::Atom(number),
                    Arg::Atom("(BODY.PEEK[])"),
                ],
            )
            .await?;
        data.iter()
            .find_map(|d| d.literals.first())
            .filter(|raw| !raw.is_empty())
            .map(|raw| Part::parse(raw))
            .ok_or_else(|| Fault::invalid("This message is no longer in the selected mailbox."))
    }
    .await;
    b.logout().await;
    result
}
/// Checked attachment files: `(name, bytes)`.
pub(super) fn files(paths: &[String]) -> Result<Vec<(String, Vec<u8>)>> {
    let mut total = 0;
    let mut out = vec![];
    for given in paths {
        let not_file = || {
            Fault::invalid(format!(
                "{given} is not a file that can be attached; give its full path."
            ))
        };
        let path = std::path::Path::new(given);
        if !path.is_absolute() || !path.is_file() {
            return Err(not_file());
        }
        let checked = attachments::checked_path(given)?;
        if checked.metadata().map_err(|_| not_file())?.len() > MAX_ATTACHMENT_BYTES - total {
            return Err(Fault::invalid(
                "The attachments are larger than 20 MB together, more than mail servers usually accept; share a link instead.",
            ));
        }
        let data = happy_bot_core::read_regular(&checked, MAX_ATTACHMENT_BYTES - total)
            .map_err(|_| not_file())?;
        total += data.len() as u64;
        out.push((
            checked
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default(),
            data,
        ));
    }
    Ok(out)
}
fn internal_date() -> String {
    format!(
        "\"{}\"",
        chrono::Local::now().format("%d-%b-%Y %H:%M:%S %z")
    )
}
/// Save the message in Drafts; the folder used.
pub(super) async fn draft(m: &Mail, message: &[u8]) -> Result<String> {
    let mut b = Imap::open(m).await?;
    let result = async {
        let folder = match b.folder("\\Drafts", &m.drafts_folder).await? {
            f if f.is_empty() => "Drafts".to_owned(),
            f => f,
        };
        let date = internal_date();
        b.command(
            "APPEND",
            &[
                Arg::Text(&folder),
                Arg::Atom("(\\Draft \\Seen)"),
                Arg::Atom(&date),
                Arg::Bytes(message),
            ],
        )
        .await
        .map_err(|_| {
            Fault::invalid(format!(
                "The mail server would not save the draft in {folder}."
            ))
        })?;
        Ok(folder)
    }
    .await;
    b.logout().await;
    result
}
pub(super) fn sender(m: &Mail) -> &str {
    if m.address.is_empty() {
        &m.user
    } else {
        &m.address
    }
}
pub(super) fn bare(address: &str) -> String {
    match (address.rfind('<'), address.rfind('>')) {
        (Some(a), Some(b)) if a < b => address[a + 1..b].trim().to_owned(),
        _ => address.trim().to_owned(),
    }
}
/// Send through SMTP and keep a copy in Sent; the reference's sentence.
pub(super) async fn send(m: &Mail, recipients: &[String], message: &[u8]) -> Result<String> {
    let from = sender(m);
    let mut smtp = Smtp::open(m).await?;
    let to: Vec<String> = recipients.iter().map(|r| bare(r)).collect();
    let sent = smtp.send(&bare(from), &to, message).await;
    smtp.quit().await;
    sent?;
    let copy = async {
        let mut b = Imap::open(m).await?;
        let folder = b.folder("\\Sent", "").await?;
        if !folder.is_empty() {
            let date = internal_date();
            b.command(
                "APPEND",
                &[
                    Arg::Text(&folder),
                    Arg::Atom("(\\Seen)"),
                    Arg::Atom(&date),
                    Arg::Bytes(message),
                ],
            )
            .await?;
        }
        b.logout().await;
        Ok::<_, Fault>(())
    };
    Ok(match copy.await {
        Ok(()) => "Sent.".into(),
        Err(_) => "Sent (no copy could be kept in the Sent folder).".into(),
    })
}
pub(super) fn compose(
    m: &Mail,
    to: &[String],
    cc: &[String],
    subject: &str,
    body: &str,
    reply_id: &str,
    files: &[(String, Vec<u8>)],
) -> Result<Vec<u8>> {
    let from = sender(m);
    let random = super::super::store::random_id()?;
    Ok(compose::compose(
        &compose::Outgoing {
            from,
            to,
            cc,
            subject,
            body,
            reply_id,
            files,
        },
        &random,
    )
    .0)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn autoconfig_and_addresses() {
        let xml = "<clientConfig><emailProvider><incomingServer type=\"imap\"><hostname>mx.example.org</hostname><port>143</port><socketType>STARTTLS</socketType><username>%EMAILLOCALPART%</username></incomingServer><outgoingServer type=\"smtp\"><hostname>out.example.org</hostname><port>465</port><socketType>SSL</socketType></outgoingServer></emailProvider></clientConfig>";
        let found = autoconfig(xml, "me@example.org").unwrap();
        assert_eq!(
            found,
            json!({"imap_host":"mx.example.org","imap_port":143,"imap_security":"starttls","smtp_host":"out.example.org","smtp_port":465,"smtp_security":"ssl","user":"me"})
        );
        assert_eq!(bare("Me <me@example.org>"), "me@example.org");
        let local = Mail {
            imap_host: "127.0.0.1".into(),
            smtp_host: "localhost".into(),
            ..Default::default()
        };
        assert!(allowed(true, &local));
        assert!(!allowed(
            true,
            &Mail {
                imap_host: "imap.example.org".into(),
                ..Default::default()
            }
        ));
    }
}
