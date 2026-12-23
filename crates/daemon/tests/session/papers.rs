//! PDF files and pictures, read by the real daemon with the parts of Windows.
//!
//! `fixtures/ticket.pdf` has text on its first page and only a picture of text on
//! its second, `fixtures/ticket.png`. The reader is the daemon's own program,
//! which it starts for each file, so these checks need the built daemon. On Linux
//! `tests/meaning.py` covers the programs that do this work.
use super::{
    harness::Desk,
    services::{account, mailbox},
};
use base64::{Engine, engine::general_purpose::STANDARD};
use serde_json::json;
use std::fs;

const PDF: &[u8] = include_bytes!("../fixtures/ticket.pdf");
const PICTURE: &[u8] = include_bytes!("../fixtures/ticket.png");

#[test]
fn a_pdf_file_is_attached_with_its_text() {
    let d = Desk::new();
    let preview = |name: &str, bytes: &[u8]| {
        fs::write(d.at(name), bytes).unwrap();
        let paths = json!({"paths":[d.at(name)]});
        d.daemon.send("POST", "/attachments/preview", &paths)
    };
    let (status, ticket) = preview("ticket.pdf", PDF);
    let shown = ticket.to_string();
    assert_eq!(status, 200, "{shown}");
    assert!(
        shown.contains("Booking for Ana Müller") && shown.contains("96.40 EUR"),
        "{shown}"
    );
    let (status, damaged) = preview("damaged.pdf", &PDF[..400]);
    assert_ne!(status, 200);
    assert!(
        damaged["error"].to_string().contains("could not be read"),
        "{damaged}"
    );
}

#[test]
fn the_assistant_reads_a_picture() {
    let d = Desk::new();
    fs::write(d.at("ticket.png"), PICTURE).unwrap();
    let text = d.quiet("text_from_image", json!({"path":d.at("ticket.png")}));
    assert!(
        text.contains("48213") && text.contains("coach 12"),
        "{text}"
    );
    // Windows reads a picture that is cut off as far as it goes.
    fs::write(d.at("words.png"), "Not a picture").unwrap();
    d.refused("text_from_image", json!({"path":d.at("words.png")}));
}

#[test]
fn a_scanned_page_in_a_mail_is_read() {
    let lines: Vec<_> = STANDARD
        .encode(PDF)
        .as_bytes()
        .chunks(76)
        .map(|line| String::from_utf8_lossy(line).into_owned())
        .collect();
    let port = mailbox(
        Default::default(),
        format!(
            "From: Ana <ana@example.org>\r\nTo: me@example.org\r\nSubject: Ticket\r\nDate: Thu, 17 Dec 2026 10:00:00 +0000\r\nMessage-ID: <m2@example.org>\r\nContent-Type: multipart/mixed; boundary=b\r\n\r\n--b\r\nContent-Type: text/plain\r\n\r\nHere it is.\r\n--b\r\nContent-Type: application/pdf; name=ticket.pdf\r\nContent-Disposition: attachment; filename=ticket.pdf\r\nContent-Transfer-Encoding: base64\r\n\r\n{}\r\n--b--\r\n",
            lines.join("\r\n")
        ),
    );
    let d = Desk::with(|config, _| config["pim"] = json!({"mail":account(port)}));
    let mail = d.quiet("read_mail", json!({"id":"7"}));
    assert!(mail.contains("Booking for Ana Müller"), "{mail}");
    let file = d.quiet("read_mail", json!({"id":"7","attachment":1}));
    let (first, second) = (file.find("Booking for Ana"), file.find("48213"));
    assert!(first.is_some() && first < second, "{file}");
}
