//! The IMAP commands the mail tools need (RFC 3501): login, list, select
//! read-only, UID search, UID fetch with `BODY.PEEK` (reading never marks
//! mail as read), append and logout (reference `mail_client.py` over
//! `imaplib`).
//!
//! `Imap::open` connects through `wire::Wire` (TLS, or STARTTLS sent here
//! before signing in), reads the greeting and logs in. Strings are sent
//! quoted, or as literals when they are not plain ASCII, waiting for the
//! server's continuation. Responses are collected up to the tagged status
//! with their literals, so a FETCH body arrives byte for byte. A refused
//! login says so plainly; Gmail gets its app-password advice.
use super::{
    super::api::{Fault, Result},
    wire::Wire,
};
use happy_bot_core::schema::Mail;
use regex::Regex;
use std::sync::LazyLock;

pub(super) struct Untagged {
    pub text: String,
    pub literals: Vec<Vec<u8>>,
}
pub(super) enum Arg<'a> {
    Atom(&'a str),
    Text(&'a str),
    Bytes(&'a [u8]),
}
pub(super) struct Imap {
    wire: Wire,
    tag: u32,
}
pub(super) fn gmail(account: &Mail, protocol: &str) -> bool {
    let host = if protocol == "smtp" {
        &account.smtp_host
    } else {
        &account.imap_host
    };
    let host = host.to_ascii_lowercase();
    let host = host.trim_end_matches('.');
    host == format!("{protocol}.gmail.com") || host == format!("{protocol}.googlemail.com")
}
pub(super) fn login_password(account: &Mail, protocol: &str) -> String {
    static APP: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"^[a-zA-Z]{4}(?: [a-zA-Z]{4}){3}$").unwrap());
    if gmail(account, protocol) && APP.is_match(&account.password) {
        account.password.replace(' ', "")
    } else {
        account.password.clone()
    }
}
pub(super) fn login_error(account: &Mail, protocol: &str) -> Fault {
    if gmail(account, protocol) {
        return Fault::invalid(
            "Google declined the Gmail sign-in. Use your full email address and a Google app password created for Happy Bot with 2-Step Verification enabled. If you changed your Google password, create a new app password. Work or school policies may restrict this option.",
        );
    }
    Fault::invalid(format!(
        "The {} did not accept the user name or password.",
        if protocol == "smtp" {
            "outgoing mail server"
        } else {
            "mail server"
        }
    ))
}
fn failed() -> Fault {
    Fault::invalid("The incoming mail server could not complete the IMAP connection.")
}
fn literal_size(line: &str) -> Option<usize> {
    let open = line.strip_suffix('}')?.rfind('{')?;
    line[open + 1..line.len() - 1]
        .trim_end_matches('+')
        .parse()
        .ok()
}
impl Imap {
    pub async fn open(account: &Mail) -> Result<Self> {
        let wire = Wire::connect(
            &account.imap_host,
            account.imap_port,
            &account.imap_security,
        )
        .await?;
        let mut imap = Self { wire, tag: 0 };
        let greeting = imap.wire.line().await?;
        if !greeting.starts_with("* OK") && !greeting.starts_with("* PREAUTH") {
            return Err(failed());
        }
        if imap.wire.needs_starttls() {
            imap.command("STARTTLS", &[]).await?;
            imap.wire.upgrade().await?;
        }
        let password = login_password(account, "imap");
        match imap
            .command("LOGIN", &[Arg::Text(&account.user), Arg::Text(&password)])
            .await
        {
            Ok(_) => Ok(imap),
            Err(e) if e.code == "rejected" => Err(login_error(account, "imap")),
            Err(e) => Err(e),
        }
    }
    async fn send_args(&mut self, head: String, args: &[Arg<'_>]) -> Result<()> {
        let mut pending = head.into_bytes();
        for arg in args {
            pending.push(b' ');
            let bytes: &[u8] = match arg {
                Arg::Atom(a) => {
                    pending.extend_from_slice(a.as_bytes());
                    continue;
                }
                Arg::Text(t) if t.is_ascii() && !t.contains(['\r', '\n']) => {
                    pending.push(b'"');
                    pending
                        .extend_from_slice(t.replace('\\', "\\\\").replace('"', "\\\"").as_bytes());
                    pending.push(b'"');
                    continue;
                }
                Arg::Text(t) => t.as_bytes(),
                Arg::Bytes(b) => b,
            };
            pending.extend_from_slice(format!("{{{}}}\r\n", bytes.len()).as_bytes());
            self.wire.send(&pending).await?;
            loop {
                let line = self.wire.line().await?;
                if line.starts_with('+') {
                    break;
                }
                if !line.starts_with('*') {
                    return Err(failed());
                }
            }
            pending = bytes.to_vec();
        }
        pending.extend_from_slice(b"\r\n");
        self.wire.send(&pending).await
    }
    /// Run one command; the untagged responses. A `NO`/`BAD` answer is a
    /// `rejected` fault with the server's text.
    pub async fn command(&mut self, name: &str, args: &[Arg<'_>]) -> Result<Vec<Untagged>> {
        self.tag += 1;
        let tag = format!("A{}", self.tag);
        self.send_args(format!("{tag} {name}"), args).await?;
        let mut out = vec![];
        loop {
            let mut line = self.wire.line().await?;
            let mut literals = vec![];
            while let Some(size) = literal_size(&line) {
                literals.push(self.wire.exact(size).await?);
                line.push_str(" \u{0}");
                line.push_str(&self.wire.line().await?);
            }
            if let Some(status) = line.strip_prefix(&format!("{tag} ")) {
                if status.starts_with("OK") {
                    return Ok(out);
                }
                return Err(Fault::new(
                    "rejected",
                    status.chars().take(300).collect::<String>(),
                ));
            }
            out.push(Untagged {
                text: line,
                literals,
            });
        }
    }
    /// The folder the server marks with `flag`, or `configured`.
    pub async fn folder(&mut self, flag: &str, configured: &str) -> Result<String> {
        static NAME: LazyLock<Regex> =
            LazyLock::new(|| Regex::new(r#""([^"]+)"\s*$|(\S+)\s*$"#).unwrap());
        if !configured.is_empty() {
            return Ok(configured.into());
        }
        let listing = self
            .command("LIST", &[Arg::Text(""), Arg::Text("*")])
            .await
            .unwrap_or_default();
        for item in listing {
            if item.text.to_lowercase().contains(&flag.to_lowercase()) {
                if let Some(name) = item.literals.first() {
                    return Ok(String::from_utf8_lossy(name).into_owned());
                }
                if let Some(c) = NAME.captures(&item.text) {
                    return Ok(c.get(1).or(c.get(2)).map_or("", |m| m.as_str()).to_owned());
                }
            }
        }
        Ok(String::new())
    }
    pub async fn select(&mut self, folder: &str) -> Result<()> {
        self.command("EXAMINE", &[Arg::Text(folder)])
            .await
            .map(|_| ())
            .map_err(|_| Fault::invalid("The mail server could not open the requested mailbox."))
    }
    pub async fn logout(mut self) {
        let _ = self.command("LOGOUT", &[]).await;
    }
}
