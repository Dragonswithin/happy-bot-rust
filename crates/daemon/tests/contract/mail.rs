//! Mail setup routes and mail tools against loopback fake IMAP and SMTP
//! servers.
//!
//! Without `HAPPY_BOT_MAIL_PLAINTEXT_LOOPBACK` the daemon insists on TLS, so
//! the plain-text fakes never receive a sign-in or password; the fakes log
//! every line to prove it. With it, the daemon speaks plain text to the fakes
//! on 127.0.0.1 only. `send_mail` is `danger`, so through `/tools/run` it is
//! refused and the fake SMTP server never sees DATA. `serve_imap` serves a
//! test's own message; fake `pdftotext` and `tesseract` programs stand in for
//! the document readers when `read_mail` reads its files.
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
    serve_imap(log, MESSAGE.to_owned())
}
/// A fake IMAP server whose message 7 is `message`.
fn serve_imap(log: Arc<Mutex<Log>>, message: String) -> u16 {
    let message: Arc<str> = message.into();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let (log, message) = (log.clone(), message.clone());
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
                            message.split("\r\n\r\n").next().unwrap().to_owned() + "\r\n\r\n";
                        write!(out, "* 1 FETCH (UID 7 FLAGS () BODY[HEADER.FIELDS (FROM TO SUBJECT DATE)] {{{}}}\r\n{head})\r\n", head.len()).unwrap();
                        reply(&mut out, &format!("{tag} OK done"));
                    } else if rest.starts_with("UID FETCH 7 (BODY.PEEK[])") {
                        write!(
                            out,
                            "* 1 FETCH (UID 7 BODY[] {{{}}}\r\n{message})\r\n",
                            message.len()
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
fn reply_approval_shows_the_exact_envelope_and_freezes_the_draft() {
    use super::turns::{answer, ask, mock, request, tool};
    let log = Arc::new(Mutex::new(Log::default()));
    let message =
        format!("Reply-To: \"Team, One\" <team@example.org>, two@example.org\r\n{MESSAGE}");
    let mut account = account(serve_imap(log.clone(), message), smtp(log.clone()));
    account["password"] = PASSWORD.into();
    let (model, _root, mut config) = mock();
    config["pim"] = json!({"mail":account});
    let d = launch(true, config);
    let mut stream = ask(&d, json!({"message":"Propose a reply"}));
    let (mut peer, _) = request(&model);
    tool(
        &mut peer,
        "send_mail",
        json!({"reply_to":"7","cc":["copy@example.org"],"text":"OK"}),
    );
    let card = stream.find(|e| e["type"] == "approval_required").unwrap();
    let detail = card["detail"].as_str().unwrap();
    for expected in [
        "From: me@example.org",
        "To: team@example.org, two@example.org",
        "Cc: copy@example.org",
        "Subject: Re: Trip to Nîmes",
    ] {
        assert!(detail.contains(expected), "{detail}");
    }
    assert!(!detail.contains("ana@example.org") && !detail.contains(PASSWORD));
    d.post("/approve", json!({"id":card["id"],"decision":"deny"}), 200);
    assert_eq!(stream.last().unwrap()["actions"][0]["outcome"], "declined");

    let path = d.root.path().join("notice.txt");
    fs::write(&path, "first").unwrap();
    let mut stream = ask(&d, json!({"message":"Prepare an attached draft"}));
    let (mut peer, _) = request(&model);
    tool(
        &mut peer,
        "draft_mail",
        json!({"reply_to":"7","to":["override@example.org"],
        "subject":"My title","text":"OK","attachments":[path]}),
    );
    let card = stream.find(|e| e["type"] == "approval_required").unwrap();
    let detail = card["detail"].as_str().unwrap();
    assert!(detail.contains("To: override@example.org") && detail.contains("Subject: My title"));
    fs::write(path, "changed").unwrap();
    d.post("/approve", json!({"id":card["id"],"decision":"allow"}), 200);
    let (peer, _) = request(&model);
    answer(peer, "Drafted");
    assert_eq!(stream.last().unwrap()["actions"][0]["outcome"], "done");
    let log = log.lock().unwrap();
    assert_eq!(
        log.lines
            .iter()
            .filter(|l| l.contains("UID FETCH 7"))
            .count(),
        2
    );
    assert!(
        !log.lines
            .iter()
            .any(|l| l == "DATA" || l.starts_with("MAIL FROM"))
    );
    assert_eq!(log.appended.len(), 1);
    let saved = &log.appended[0];
    assert!(saved.contains("To: override@example.org") && saved.contains("Subject: My title"));
    assert!(saved.contains("Zmlyc3Q=") && !saved.contains("Y2hhbmdlZA=="));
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

/// One MIME file part, base64-encoded.
fn mime_file(kind: &str, disposition: &str, name: &str, data: &[u8]) -> String {
    use base64::Engine;
    let encoded = base64::engine::general_purpose::STANDARD.encode(data);
    format!(
        "--b\r\nContent-Type: {kind}\r\nContent-Disposition: {disposition}; filename=\"{name}\"\r\nContent-Transfer-Encoding: base64\r\n\r\n{encoded}\r\n"
    )
}
fn docx(text: &str) -> Vec<u8> {
    let mut out = zip::ZipWriter::new(std::io::Cursor::new(vec![]));
    out.start_file(
        "word/document.xml",
        zip::write::SimpleFileOptions::default(),
    )
    .unwrap();
    write!(out, "<w:document xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\"><w:body><w:p><w:r><w:t>{text}</w:t></w:r></w:p></w:body></w:document>").unwrap();
    out.finish().unwrap().into_inner()
}

#[test]
fn read_mail_extracts_document_text_and_reads_pictures_with_ocr() {
    let mut message = "From: Ana <ana@example.org>\r\nTo: me@example.org\r\nSubject: Invoice\r\nDate: Thu, 17 Dec 2026 10:00:00 +0000\r\nContent-Type: multipart/mixed; boundary=b\r\n\r\n--b\r\nContent-Type: text/plain\r\n\r\nSee the files.\r\n".to_owned();
    message += &mime_file("image/png", "inline", "logo.png", b"\x89PNG\r\n\x1a\nlogo");
    message += &mime_file(
        "application/pdf",
        "attachment",
        "report.pdf",
        b"%PDF-1.4 fake",
    );
    message += &mime_file(
        "application/octet-stream",
        "attachment",
        "letter.docx",
        &docx("Dear Ana"),
    );
    message += &mime_file(
        "image/png",
        "attachment",
        "scan.png",
        b"\x89PNG\r\n\x1a\nscan",
    );
    message += &mime_file("text/html", "attachment", "page.html", b"<p>x</p>");
    message += "--b--\r\n";
    let log = Arc::new(Mutex::new(Log::default()));
    let (i, s) = (serve_imap(log.clone(), message), smtp(log.clone()));
    let d = launch(true, json!({"agent":{"serve_tools":true}}));
    let r = d.root.path();
    // The readers' programs: fakes that drain their input and print text.
    fakes::program(
        r,
        "pdftotext",
        "/usr/bin/cat > /dev/null\nprintf 'Invoice page\\n\\014Total: 12\\nDue: Friday\\n\\014'",
    );
    fakes::program(
        r,
        "tesseract",
        "/usr/bin/cat > /dev/null\nprintf 'Receipt from the bakery today\\n'",
    );
    let mut body = account(i, s);
    body["password"] = PASSWORD.into();
    d.post("/pim/mail", body, 200);

    let read = d.post(
        "/tools/run",
        json!({"name":"read_mail","arguments":{"id":"7"}}),
        200,
    );
    let text = read["text"].as_str().unwrap();
    assert!(
        text.starts_with(
            "Attachments: 4\nInline files: 1\n\
             Attachment 1: logo.png (inline, image/png, not previewed, Happy Bot can read attachment 1)\n\
             Attachment 2: report.pdf (application/pdf, text extracted)\n\
             Attachment 3: letter.docx (application/octet-stream, text extracted)\n\
             Attachment 4: scan.png (image/png, no text extracted, Happy Bot can try OCR on attachment 4)\n\
             Attachment 5: page.html (text/html, unsupported file type)\n\n"
        ),
        "{text}"
    );
    assert!(
        text.contains(
            "\n\nDocument fields in this excerpt use the sender's labels. Each value applies to its own field.\n\n\
             Attachment 2: report.pdf\nInvoice page\n\nTotal: 12\nDue: Friday\n\n\
             Attachment 3: letter.docx\nDear Ana\n\nMessage body:\nSee the files."
        ),
        "{text}"
    );
    let scan = d.post(
        "/tools/run",
        json!({"name":"read_mail","arguments":{"id":"7","attachment":4}}),
        200,
    );
    assert!(
        scan["text"]
            .as_str()
            .unwrap()
            .ends_with("Storage: mailbox attachment; no local copy was saved.\nTo view the original, open this email and choose its attachment by name.\n\nAttachment 4: scan.png\nReceipt from the bakery today"),
        "{scan}"
    );
    let page = d.post(
        "/tools/run",
        json!({"name":"read_mail","arguments":{"id":"7","attachment":5}}),
        200,
    );
    assert!(
        page["text"]
            .as_str()
            .unwrap()
            .ends_with("\n\nAttachment 5: page.html (unsupported file type)"),
        "{page}"
    );
}
