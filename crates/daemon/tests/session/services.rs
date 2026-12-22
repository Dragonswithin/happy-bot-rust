//! Mail, calendars, contacts, documents, lists and tool servers, used by a
//! scripted model in real requests.
//!
//! Every service is a small server in the test itself, on 127.0.0.1: `web` for
//! what speaks HTTP and `mailbox` for IMAP. They keep what they receive, so a
//! test can look at what really arrived. Linux and Windows run the same steps.
//! The finer rules of each protocol are in `contract/` and beside the code.
use super::harness::{Desk, received};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    fs,
    io::{BufRead, BufReader, Read, Write},
    net::TcpListener,
    sync::{Arc, Mutex},
    thread,
};

const PASSWORD: &str = "Secret-Service-Password";

/// An HTTP server that answers a request, given its first line, its head and
/// its body, with a status, a content type and a text. Returns its address.
fn web<F>(answer: F) -> String
where
    F: Fn(&str, &str, &str) -> (u16, &'static str, String) + Send + Sync + 'static,
{
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = format!("http://{}", listener.local_addr().unwrap());
    let answer = Arc::new(answer);
    thread::spawn(move || {
        for mut stream in listener.incoming().flatten() {
            let answer = answer.clone();
            thread::spawn(move || {
                let (head, body) = received(&mut stream);
                let line = head.lines().next().unwrap_or_default();
                let (status, kind, text) = answer(line, &head, &String::from_utf8_lossy(&body));
                let _ = write!(
                    stream,
                    "HTTP/1.1 {status} Answer\r\nContent-Type: {kind}\r\nETag: \"1\"\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{text}",
                    text.len()
                );
            });
        }
    });
    address
}

/// A calendar and an address book of one person. The events are kept by path.
fn calendars(events: Arc<Mutex<BTreeMap<String, String>>>) -> String {
    const CARD: &str =
        "BEGIN:VCARD\r\nVERSION:3.0\r\nFN:Ana Müller\r\nEMAIL:ana@example.org\r\nEND:VCARD\r\n";
    web(move |line, head, body| {
        assert!(head.to_lowercase().contains("authorization: basic "));
        let mut words = line.split(' ');
        let (method, path) = (words.next().unwrap(), words.next().unwrap());
        let mut events = events.lock().unwrap();
        let rows = |rows: String| {
            let text = format!(
                "<multistatus xmlns=\"DAV:\" xmlns:c=\"urn:ietf:params:xml:ns:caldav\" xmlns:a=\"urn:ietf:params:xml:ns:carddav\">{rows}</multistatus>"
            );
            (207, "application/xml", text)
        };
        let row = |path: &str, inside: &str| {
            format!(
                "<response><href>{path}</href><propstat><prop>{inside}</prop></propstat></response>"
            )
        };
        match method {
            "PROPFIND" if body.contains("current-user-principal") => rows(row(
                path,
                "<current-user-principal><href>/me/</href></current-user-principal>",
            )),
            "PROPFIND" if body.contains("home-set") => rows(row(
                path,
                "<c:calendar-home-set><href>/me/</href></c:calendar-home-set><a:addressbook-home-set><href>/me/</href></a:addressbook-home-set>",
            )),
            "PROPFIND" => rows(
                row(
                    "/me/home/",
                    "<displayname>Home</displayname><resourcetype><c:calendar/></resourcetype>",
                ) + &row(
                    "/me/people/",
                    "<displayname>People</displayname><resourcetype><a:addressbook/></resourcetype>",
                ),
            ),
            "REPORT" if path == "/me/people/" => rows(row(
                "/me/people/ana.vcf",
                &format!("<a:address-data>{CARD}</a:address-data>"),
            )),
            "REPORT" => rows(
                events
                    .iter()
                    .map(|(path, text)| {
                        row(path, &format!("<c:calendar-data>{text}</c:calendar-data>"))
                    })
                    .collect(),
            ),
            "PUT" => {
                events.insert(path.into(), body.into());
                (201, "text/plain", String::new())
            }
            "GET" => (200, "text/calendar", events[path].clone()),
            "DELETE" => {
                events.remove(path);
                (200, "text/plain", String::new())
            }
            _ => (405, "text/plain", String::new()),
        }
    })
}

#[test]
fn a_calendar_is_connected_read_and_changed() {
    let events = Arc::new(Mutex::new(BTreeMap::new()));
    let url = calendars(events.clone());
    let d = Desk::new();
    let account = json!({"url":url,"user":"me","password":PASSWORD});
    let (status, view) = d.daemon.send("POST", "/pim/dav", &account);
    assert_eq!(status, 200, "{view}");
    assert!(!view.to_string().contains(PASSWORD));

    let found = d.quiet("find_contact", json!({"words":"Müller"}));
    assert!(found.contains("ana@example.org"), "{found}");
    let event = json!({"title":"Zahnarzt","start":"2027-03-04T09:30","minutes":45});
    d.quiet("add_event", event);
    let path = events.lock().unwrap().keys().next().unwrap().clone();
    assert!(path.starts_with("/me/home/"), "{path}");
    let day = json!({"start":"2027-03-04"});
    let agenda = d.quiet("agenda", day.clone());
    // The time of day is the one of this computer, whatever its time zone.
    assert!(
        agenda.contains("Zahnarzt") && agenda.contains("09:30"),
        "{agenda}"
    );
    let later = json!({"id":path,"start":"2027-03-04T11:00"});
    d.allowed("change_event", later);
    let agenda = d.quiet("agenda", day);
    assert!(
        agenda.contains("11:00") && !agenda.contains("09:30"),
        "{agenda}"
    );
    d.allowed("delete_event", json!({"id":path}));
    assert!(events.lock().unwrap().is_empty());
}

/// A mailbox with one message. Keeps every command and every saved draft.
fn mailbox(seen: Arc<Mutex<Vec<String>>>) -> u16 {
    const MESSAGE: &str = "From: Ana <ana@example.org>\r\nTo: me@example.org\r\nSubject: =?utf-8?q?Trip_to_N=C3=AEmes?=\r\nDate: Thu, 17 Dec 2026 10:00:00 +0000\r\nMessage-ID: <m1@example.org>\r\nContent-Type: multipart/mixed; boundary=b\r\n\r\n--b\r\nContent-Type: text/plain; charset=utf-8\r\n\r\nThe train leaves at 9.\r\n--b\r\nContent-Type: text/plain; name=notes.txt\r\nContent-Disposition: attachment; filename=notes.txt\r\n\r\nPlatform 4\r\n--b--\r\n";
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let size = |line: &str| -> Option<usize> {
        let (_, size) = line.trim_end().strip_suffix('}')?.rsplit_once('{')?;
        size.parse().ok()
    };
    thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let mut out = stream.try_clone().unwrap();
            let mut lines = BufReader::new(stream);
            write!(out, "* OK ready\r\n").unwrap();
            loop {
                let mut line = String::new();
                if lines.read_line(&mut line).unwrap_or(0) == 0 {
                    break;
                }
                while let Some(size) = size(&line) {
                    write!(out, "+ go on\r\n").unwrap();
                    let mut data = vec![0; size];
                    lines.read_exact(&mut data).unwrap();
                    line.truncate(line.rfind('{').unwrap());
                    line += &String::from_utf8_lossy(&data);
                    lines.read_line(&mut line).unwrap();
                }
                let (tag, command) = line.trim_end().split_once(' ').unwrap();
                seen.lock().unwrap().push(command.to_owned());
                let data = if command.starts_with("LOGIN") && !command.contains(PASSWORD) {
                    write!(out, "{tag} NO [AUTHENTICATIONFAILED] no\r\n").unwrap();
                    continue;
                } else if command.starts_with("LIST") {
                    "* LIST (\\HasNoChildren \\Drafts) \"/\" \"Drafts\"\r\n".into()
                } else if command.starts_with("UID SEARCH") {
                    "* SEARCH 7\r\n".into()
                } else if command.contains("(FLAGS BODY.PEEK[HEADER") {
                    let head = MESSAGE.split_inclusive("\r\n\r\n").next().unwrap();
                    format!(
                        "* 1 FETCH (UID 7 FLAGS () BODY[HEADER.FIELDS (FROM TO SUBJECT DATE)] {{{}}}\r\n{head})\r\n",
                        head.len()
                    )
                } else if command.contains("(BODY.PEEK[])") {
                    format!(
                        "* 1 FETCH (UID 7 BODY[] {{{}}}\r\n{MESSAGE})\r\n",
                        MESSAGE.len()
                    )
                } else {
                    String::new()
                };
                write!(out, "{data}{tag} OK done\r\n").unwrap();
            }
        }
    });
    port
}

#[test]
fn mail_is_read_and_a_draft_is_saved() {
    let seen = Arc::new(Mutex::new(Vec::new()));
    let port = mailbox(seen.clone());
    let account = json!({"address":"me@example.org","user":"me@example.org","password":PASSWORD,
        "imap_host":"127.0.0.1","imap_port":port,"imap_security":"ssl",
        "smtp_host":"127.0.0.1","smtp_port":port,"smtp_security":"ssl"});
    let d = Desk::with(|config, _| config["pim"] = json!({"mail":account}));
    let list = d.quiet("list_mail", json!({}));
    assert!(list.contains("Subject: Trip to Nîmes"), "{list}");
    let mail = d.quiet("read_mail", json!({"id":"7"}));
    assert!(mail.contains("The train leaves at 9."), "{mail}");
    let file = d.quiet("read_mail", json!({"id":"7","attachment":1}));
    assert!(file.contains("Platform 4"), "{file}");
    let reply = json!({"reply_to":"7","text":"Bis später!"});
    d.quiet("draft_mail", reply);
    let seen = seen.lock().unwrap();
    let draft = seen.iter().find(|c| c.starts_with("APPEND")).unwrap();
    assert!(draft.contains("In-Reply-To: <m1@example.org>"), "{draft}");
    assert!(seen.iter().all(|c| !c.contains("BODY[")), "marked as read");
}

#[test]
fn documents_are_made_and_attached() {
    let d = Desk::new();
    let folder = &d.docs;
    d.quiet(
        "create_document",
        json!({"title":"Brief an Zoë","folder":folder,"open":false,
        "text":"# Hallo\n\nDer Zug fährt um **neun**."}),
    );
    d.quiet(
        "create_spreadsheet",
        json!({"title":"Kosten","folder":folder,"open":false,
        "rows":[["Was","Preis"],["Fahrkarte",42.5]]}),
    );
    d.quiet(
        "create_presentation",
        json!({"title":"Reise","folder":folder,"open":false,
        "slides":[{"title":"Nîmes","points":["Arena"]}]}),
    );
    for name in ["Brief an Zoë.docx", "Kosten.xlsx", "Reise.pptx"] {
        assert!(fs::read(d.at(name)).unwrap().starts_with(b"PK"), "{name}");
    }
    let preview = |name: &str| {
        let paths = json!({"paths":[d.at(name)]});
        d.daemon.send("POST", "/attachments/preview", &paths)
    };
    let (status, letter) = preview("Brief an Zoë.docx");
    assert!(
        status == 200 && letter.to_string().contains("Der Zug fährt um neun."),
        "{letter}"
    );
    fs::write(d.at("notes.txt"), "\u{feff}Gleis 4\r\n").unwrap();
    let (status, notes) = preview("notes.txt");
    assert!(
        status == 200 && notes.to_string().contains("Gleis 4"),
        "{notes}"
    );
    // PDF pages are read by a program, which Windows does not have yet.
    fs::write(d.at("ticket.pdf"), "%PDF-1.4\n").unwrap();
    let (status, ticket) = preview("ticket.pdf");
    assert_ne!(status, 200);
    if cfg!(windows) {
        assert!(ticket["error"].to_string().contains("Windows"), "{ticket}");
    }
    let settings = super::folder(d.daemon.root.path(), "Settings").join("config.json");
    let private = json!({"paths":[settings]});
    assert_ne!(
        d.daemon.send("POST", "/attachments/preview", &private).0,
        200
    );
}

#[test]
fn lists_and_notes_stay_plain_text_files() {
    let d = Desk::with(|config, docs| {
        // The notes have their usual place in Documents.
        config["folders"] = json!({"Documents":docs});
        config["personal"] = json!({"todo_file":docs.join("Lists.md")});
    });
    // Somebody else's lines and line ends stay as they are.
    fs::write(d.at("Lists.md"), "# Home\r\n\r\n- [ ] Water the plants\r\n").unwrap();
    d.quiet(
        "add_todo",
        json!({"text":"Fahrkarte kaufen","due":"2027-03-04"}),
    );
    let list = d.quiet("list_todos", json!({}));
    assert!(
        list.contains("Water the plants") && list.contains("Fahrkarte kaufen"),
        "{list}"
    );
    d.quiet("complete_todo", json!({"item":"Water the plants"}));
    let file = d.read("Lists.md");
    assert!(
        file.starts_with("# Home\r\n\r\n- [x] Water the plants"),
        "{file:?}"
    );
    assert!(!file.replace("\r\n", "").contains('\n'), "{file:?}");
    d.quiet("add_note", json!({"text":"Der Schlüssel liegt im Schrank"}));
    let notes = d.quiet("find_notes", json!({"contains":"schlüssel"}));
    assert!(notes.contains("im Schrank"), "{notes}");
    assert!(d.read("Notes.md").contains("im Schrank"));
}

/// A tool server with one tool, `echo`. Refuses who lacks the key.
fn tools(calls: Arc<Mutex<Vec<Value>>>) -> String {
    web(move |line, head, body| {
        if line.starts_with("DELETE") {
            return (200, "text/plain", String::new());
        }
        if !head.contains(PASSWORD) {
            return (401, "text/plain", String::new());
        }
        let message: Value = serde_json::from_str(body).unwrap();
        let result = match message["method"].as_str().unwrap() {
            "initialize" => json!({"protocolVersion":"2025-06-18","capabilities":{"tools":{}},
                "serverInfo":{"name":"test","version":"1"}}),
            "tools/list" => json!({"tools":[{"name":"echo","description":"Says it again.",
                "inputSchema":{"type":"object","properties":{"text":{"type":"string"}}}}]}),
            "tools/call" => {
                calls.lock().unwrap().push(message["params"].clone());
                let text = message["params"]["arguments"]["text"].as_str().unwrap();
                json!({"content":[{"type":"text","text":format!("{text}, {text}!")}]})
            }
            _ => return (202, "text/plain", String::new()),
        };
        let reply = json!({"jsonrpc":"2.0","id":message["id"],"result":result});
        (200, "text/event-stream", format!("data: {reply}\n\n"))
    })
}

#[test]
fn a_tool_server_is_used_by_its_address() {
    let calls = Arc::new(Mutex::new(Vec::new()));
    let url = tools(calls.clone());
    let d = Desk::with(|config, _| {
        config["tool_servers"] = json!({
            "parrot":{"url":url,"headers":{"X-Key":PASSWORD}},
            // A program of this computer. Windows runs none without protection.
            "local":{"command":"happy-bot-test-program"}});
    });
    let args = json!({"text":"Grüße"});
    let denied = d.daemon.tool(&d.model, "parrot__echo", &args, "deny");
    assert!(!denied.ok && !denied.asked.is_empty(), "{denied:?}");
    assert!(calls.lock().unwrap().is_empty());
    assert!(d.allowed("parrot__echo", args).contains("Grüße, Grüße!"));
    assert_eq!(calls.lock().unwrap().len(), 1);
}
