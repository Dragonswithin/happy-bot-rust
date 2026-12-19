//! Sending one message over SMTP (RFC 5321) with `AUTH PLAIN` or
//! `AUTH LOGIN` (reference `mail_client._smtp` and `send` over `smtplib`).
//!
//! `Smtp::open` connects through `wire::Wire` (TLS, or STARTTLS sent here
//! and followed by a fresh `EHLO`), greets with `EHLO` and logs in; a refused login says so
//! plainly. `send` gives the envelope sender and every recipient, then the
//! message with dot-stuffing. Only the approved `send_mail` path calls it.
use super::{
    super::api::{Fault, Result},
    imap::{login_error, login_password},
    wire::Wire,
};
use base64::{Engine, engine::general_purpose::STANDARD};
use happy_bot_core::schema::Mail;

pub(super) struct Smtp {
    wire: Wire,
    host: String,
}
impl Smtp {
    async fn reply(&mut self) -> Result<(u16, String)> {
        let mut text = String::new();
        loop {
            let line = self.wire.line().await?;
            let code = line
                .get(..3)
                .and_then(|c| c.parse().ok())
                .ok_or_else(|| self.broken())?;
            text.push_str(line.get(4..).unwrap_or_default());
            text.push('\n');
            if line.as_bytes().get(3) != Some(&b'-') {
                return Ok((code, text));
            }
        }
    }
    fn broken(&self) -> Fault {
        Fault::new(
            "unavailable",
            format!(
                "The outgoing mail server {} did not answer securely.",
                self.host
            ),
        )
    }
    async fn expect(&mut self, line: &str, ok: &[u16]) -> Result<(u16, String)> {
        self.wire.send(format!("{line}\r\n").as_bytes()).await?;
        let (code, text) = self.reply().await?;
        if !ok.contains(&code) {
            return Err(Fault::new("rejected", format!("{code} {}", text.trim())));
        }
        Ok((code, text))
    }
    pub async fn open(account: &Mail) -> Result<Self> {
        let wire = Wire::connect(
            &account.smtp_host,
            account.smtp_port,
            &account.smtp_security,
        )
        .await?;
        let mut smtp = Self {
            wire,
            host: account.smtp_host.clone(),
        };
        if smtp.reply().await?.0 != 220 {
            return Err(smtp.broken());
        }
        let (_, mut features) = smtp.expect("EHLO happy-bot.local", &[250]).await?;
        if smtp.wire.needs_starttls() {
            smtp.expect("STARTTLS", &[220]).await?;
            smtp.wire.upgrade().await?;
            // The capabilities offered before encryption are discarded.
            features = smtp.expect("EHLO happy-bot.local", &[250]).await?.1;
        }
        let password = login_password(account, "smtp");
        let auth = if features.to_ascii_uppercase().contains("PLAIN") {
            let token = STANDARD.encode(format!("\0{}\0{password}", account.user));
            smtp.expect(&format!("AUTH PLAIN {token}"), &[235]).await
        } else {
            match smtp.expect("AUTH LOGIN", &[334]).await {
                Ok(_) => match smtp.expect(&STANDARD.encode(&account.user), &[334]).await {
                    Ok(_) => smtp.expect(&STANDARD.encode(&password), &[235]).await,
                    Err(e) => Err(e),
                },
                Err(e) => Err(e),
            }
        };
        match auth {
            Ok(_) => Ok(smtp),
            Err(e) if e.code == "rejected" => Err(login_error(account, "smtp")),
            Err(e) => Err(e),
        }
    }
    pub async fn send(&mut self, from: &str, recipients: &[String], message: &[u8]) -> Result<()> {
        let refused = |e: Fault| Fault::failed(format!("The message was not sent: {}", e.message));
        self.expect(&format!("MAIL FROM:<{from}>"), &[250])
            .await
            .map_err(refused)?;
        for to in recipients {
            self.expect(&format!("RCPT TO:<{to}>"), &[250, 251])
                .await
                .map_err(refused)?;
        }
        self.expect("DATA", &[354]).await.map_err(refused)?;
        let mut data = Vec::with_capacity(message.len() + 8);
        for line in message.split_inclusive(|b| *b == b'\n') {
            if line.starts_with(b".") {
                data.push(b'.');
            }
            data.extend_from_slice(line);
        }
        if !data.ends_with(b"\r\n") {
            data.extend_from_slice(b"\r\n");
        }
        data.extend_from_slice(b".\r\n");
        self.wire.send(&data).await?;
        let (code, text) = self.reply().await?;
        if code != 250 {
            return Err(Fault::failed(format!(
                "The message was not sent: {code} {}",
                text.trim()
            )));
        }
        Ok(())
    }
    pub async fn quit(mut self) {
        let _ = self.expect("QUIT", &[221]).await;
    }
}
