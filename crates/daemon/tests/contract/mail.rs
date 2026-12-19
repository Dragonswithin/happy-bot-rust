//! Mail setup routes and mail tools against loopback fake IMAP and SMTP
//! servers.
//!
//! Without `HAPPY_BOT_MAIL_PLAINTEXT_LOOPBACK` the daemon must refuse every
//! account before connecting (this build has no TLS stream); the fakes
//! count connections to prove it. With it, the daemon speaks plain text to
//! the fakes on 127.0.0.1 only. `send_mail` is `danger`, so through
//! `/tools/run` it is refused and the fake SMTP server never sees DATA.
use super::*;
use std::{
    io::{BufRead, BufReader},
    net::TcpListener,
    sync::{Arc, Mutex},
};

const PASSWORD: &str = "Secret-Mail-Password";
const MESSAGE: &str = "From: Ana <ana@example.org>\r\nTo: me@example.org\r\nSubject: =?utf-8?q?Trip_to_N=C3=AEmes?=\r\nDate: Thu, 17 Dec 2026 10:00:00 +0000\r\nMessage-ID: <m1@example.org>\r\nContent-Type: multipart/mixed; boundary=b\r\n\r\n--b\r\nContent-Type: text/plain; charset=utf-8\r\n\r\nThe train leaves at 9.\r\n--b\r\nContent-Type: text/plain; name=notes.txt\r\nContent-Disposition: attachment; filename=notes.txt\r\n\r\nPlatform 4\r\n--b--\r\n";

#[derive(Default)]
struct Log {
    connections: usize,
    lines: Vec<String>,
    appended: Vec<String>,
}
fn literal(line: &str) -> Option<usize> {
    line.trim_end()
        .strip_suffix('}')?
        .rsplit_once('{')?
        .1
        .parse()
        .ok()
}
fn imap(log: Arc<Mutex<Log>>) -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let log = log.clone();
            thread::spawn(move || {
                log.lock().unwrap().connections += 1;
                let mut out = stream.try_clone().unwrap();
                let mut reader = BufReader::new(stream);
                writeln!(out, "* OK fake IMAP ready\r").unwrap();
                loop {
                    let mut line = String::new();
                    if reader.read_line(&mut line).unwrap_or(0) == 0 {
                        return;
                    }
                    let mut data = Vec::new();
                    let mut pending = literal(&line);
                    while let Some(n) = pending {
                        write!(out, "+ go\r\n").unwrap();
                        let mut buf = vec![0; n];
                        reader.read_exact(&mut buf).unwrap();
                        data.push(String::from_utf8_lossy(&buf).into_owned());
                        let mut rest = String::new();
                        reader.read_line(&mut rest).unwrap();
                        pending = literal(&rest);
                        line = format!("{} {rest}", line.trim_end());
                    }
                    log.lock().unwrap().lines.push(line.trim_end().to_owned());
                    let (tag, rest) = line.trim_end().split_once(' ').unwrap();
                    let reply =
                        |out: &mut std::net::TcpStream, s: &str| write!(out, "{s}\r\n").unwrap();
                    if rest.starts_with("LOGIN") {
                        if rest.contains(PASSWORD) {
                            reply(&mut out, &format!("{tag} OK logged in"));
                        } else {
                            reply(&mut out, &format!("{tag} NO [AUTHENTICATIONFAILED] bad"));
                        }
                    } else if rest.starts_with("LIST") {
                        reply(
                            &mut out,
                            "* LIST (\\HasNoChildren \\Drafts) \"/\" \"Drafts\"",
                        );
                        reply(&mut out, "* LIST (\\HasNoChildren \\Sent) \"/\" Sent");
                        reply(&mut out, &format!("{tag} OK done"));
                    } else if rest.starts_with("UID SEARCH") {
                        reply(
                            &mut out,
                            if rest.contains("Nimes")
                                || rest.contains("ALL") && !rest.contains("TEXT")
                            {
                                "* SEARCH 7"
                            } else {
                                "* SEARCH"
                            },
                        );
                        reply(&mut out, &format!("{tag} OK done"));
                    } else if rest.starts_with("UID FETCH 7 (FLAGS BODY.PEEK[HEADER") {
                        let head =
                            MESSAGE.split("\r\n\r\n").next().unwrap().to_owned() + "\r\n\r\n";
                        write!(out, "* 1 FETCH (UID 7 FLAGS () BODY[HEADER.FIELDS (FROM TO SUBJECT DATE)] {{{}}}\r\n{head})\r\n", head.len()).unwrap();
                        reply(&mut out, &format!("{tag} OK done"));
                    } else if rest.starts_with("UID FETCH 7 (BODY.PEEK[])") {
                        write!(
                            out,
                            "* 1 FETCH (UID 7 BODY[] {{{}}}\r\n{MESSAGE})\r\n",
                            MESSAGE.len()
                        )
                        .unwrap();
                        reply(&mut out, &format!("{tag} OK done"));
                    } else if rest.starts_with("APPEND") {
                        log.lock().unwrap().appended.push(format!(
                            "{}\n{}",
                            rest.split('{').next().unwrap(),
                            data.join("")
                        ));
                        reply(&mut out, &format!("{tag} OK appended"));
                    } else if rest.starts_with("LOGOUT") {
                        reply(&mut out, "* BYE");
                        reply(&mut out, &format!("{tag} OK bye"));
                        return;
                    } else {
                        reply(&mut out, &format!("{tag} OK done"));
                    }
                }
            });
        }
    });
    port
}
fn smtp(log: Arc<Mutex<Log>>) -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let log = log.clone();
            thread::spawn(move || {
                log.lock().unwrap().connections += 1;
                let mut out = stream.try_clone().unwrap();
                let mut reader = BufReader::new(stream);
                write!(out, "220 fake SMTP\r\n").unwrap();
                loop {
                    let mut line = String::new();
                    if reader.read_line(&mut line).unwrap_or(0) == 0 {
                        return;
                    }
                    log.lock().unwrap().lines.push(line.trim_end().to_owned());
                    let reply = match line.split_whitespace().next().unwrap_or("") {
                        "EHLO" => "250-fake\r\n250 AUTH PLAIN LOGIN",
                        "AUTH" => "235 ok",
                        "QUIT" => "221 bye",
                        _ => "250 ok",
                    };
                    write!(out, "{reply}\r\n").unwrap();
                    if line.starts_with("QUIT") {
                        return;
                    }
                }
            });
        }
    });
    port
}
fn launch(plain: bool, config: Value) -> Daemon {
    let root = make_root();
    fs::write(
        root.path().join("config/happy-bot/config.json"),
        config.to_string(),
    )
    .unwrap();
    let mut cmd = command(root.path(), "0");
    if plain {
        cmd.env("HAPPY_BOT_MAIL_PLAINTEXT_LOOPBACK", "1");
    }
    Daemon::start_command(root, cmd)
}
fn account(imap: u16, smtp: u16) -> Value {
    json!({"address":"me@example.org","imap_host":"127.0.0.1","imap_port":imap,"imap_security":"ssl","smtp_host":"127.0.0.1","smtp_port":smtp,"smtp_security":"starttls","user":"me@example.org"})
}

#[test]
fn guesses_and_never_signs_in_without_tls() {
    let log = Arc::new(Mutex::new(Log::default()));
    let (i, s) = (imap(log.clone()), smtp(log.clone()));
    let d = launch(false, json!({"agent":{"local_only":true}}));
    let gmail = d.post("/pim/mail/guess", json!({"address":"me@gmail.com"}), 200);
    assert_eq!(gmail["found"], "gmail");
    let guessed = d.post("/pim/mail/guess", json!({"address":"me@example.org"}), 200);
    assert_eq!(guessed["imap_host"], "imap.example.org");
    assert_eq!(guessed["found"], "guessed");
    d.post("/pim/mail/guess", json!({"address":"nobody"}), 400);
    // The fixtures speak plain text: the TLS handshake fails before sign-in.
    let mut body = account(i, s);
    body["password"] = PASSWORD.into();
    let refused = d.post("/pim/mail/check", body.clone(), 400);
    assert!(
        refused["error"].as_str().unwrap().contains("securely")
            || refused["error"].as_str().unwrap().contains("identity"),
        "{refused}"
    );
    body["imap_security"] = "none".into();
    d.post("/pim/mail/check", body, 400);
    let seen = log.lock().unwrap();
    assert!(
        seen.lines
            .iter()
            .all(|l| !l.contains(PASSWORD) && !l.to_ascii_uppercase().contains("LOGIN")),
        "the password never crossed the network: {:?}",
        seen.lines
    );
}

#[test]
fn check_save_list_read_draft_and_gate_sending() {
    let log = Arc::new(Mutex::new(Log::default()));
    let (i, s) = (imap(log.clone()), smtp(log.clone()));
    let d = launch(true, json!({"agent":{"serve_tools":true}}));
    let mut body = account(i, s);
    body["password"] = "wrong".into();
    let wrong = d.post("/pim/mail/check", body.clone(), 400);
    assert_eq!(
        wrong["error"],
        "The mail server did not accept the user name or password."
    );
    body["password"] = PASSWORD.into();
    assert_eq!(
        d.post("/pim/mail/check", body.clone(), 200)["message"],
        "Both mail servers accepted the login."
    );
    let view = d.post("/pim/mail", body, 200);
    assert_eq!(view["mail"]["ready"], true);
    assert_eq!(view["mail"]["has_password"], true);
    assert!(!view.to_string().contains(PASSWORD));
    assert!(!d.get("/pim").to_string().contains(PASSWORD));
    // A null password keeps the saved one for the same server and user.
    let mut again = account(i, s);
    again["password"] = Value::Null;
    d.post("/pim/mail/check", again, 200);

    let listed = d.post(
        "/tools/run",
        json!({"name":"list_mail","arguments":{"query":"Nimes"}}),
        200,
    );
    let text = listed["text"].as_str().unwrap();
    assert!(
        text.contains("Match 1 (unread)\nSubject: Trip to Nîmes\nFrom: Ana <ana@example.org>"),
        "{text}"
    );
    assert!(text.contains("[id 7]"));
    let read = d.post(
        "/tools/run",
        json!({"name":"read_mail","arguments":{"id":"7"}}),
        200,
    );
    let text = read["text"].as_str().unwrap();
    assert!(
        text.contains("Attachments: 1\nAttachment 1: notes.txt (text/plain, text extracted)"),
        "{text}"
    );
    assert!(text.contains("Message body:\nThe train leaves at 9."));
    assert!(text.contains("Mailbox message ID: 7"));
    let attachment = d.post(
        "/tools/run",
        json!({"name":"read_mail","arguments":{"id":"7","attachment":1}}),
        200,
    );
    assert!(
        attachment["text"]
            .as_str()
            .unwrap()
            .ends_with("Attachment 1: notes.txt\nPlatform 4"),
        "{attachment}"
    );
    assert!(
        log.lock()
            .unwrap()
            .lines
            .iter()
            .all(|l| !l.contains("BODY[]") || l.contains("PEEK")),
        "reading never marks mail read"
    );
    let draft = d.post(
        "/tools/run",
        json!({"name":"draft_mail","arguments":{"reply_to":"7","text":"See you there"}}),
        200,
    );
    assert_eq!(draft["succeeded"], true, "{draft}");
    assert!(
        draft["text"]
            .as_str()
            .unwrap()
            .starts_with("Saved a draft to Ana <ana@example.org> in Drafts: Re: Trip to Nîmes")
    );
    let appended = log.lock().unwrap().appended.clone();
    assert!(
        appended[0].starts_with("APPEND \"Drafts\" (\\Draft \\Seen)"),
        "{appended:?}"
    );
    assert!(appended[0].contains("In-Reply-To: <m1@example.org>"));
    let file = d.root.path().join("notes.txt");
    fs::write(&file, "x").unwrap();
    let upload = d.post("/tools/run", json!({"name":"draft_mail","arguments":{"to":["a@example.org"],"text":"x","attachments":[file]}}), 200);
    assert_eq!(upload["succeeded"], false, "uploading files asks first");
    let send = d.post(
        "/tools/run",
        json!({"name":"send_mail","arguments":{"to":["a@example.org"],"text":"hi"}}),
        200,
    );
    assert_eq!(send["succeeded"], false);
    assert!(
        !log.lock().unwrap().lines.iter().any(|l| l == "DATA"),
        "nothing was sent without approval"
    );
}
