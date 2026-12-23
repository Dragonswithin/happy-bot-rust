//! Documents, pictures and sound, read and made by the real daemon with the parts of Windows.
//!
//! `fixtures/ticket.pdf` has text on its first page and only a picture of text on
//! its second, `fixtures/ticket.png`. The reader is the daemon's own program,
//! which it starts for each file, so these checks need the built daemon. The checks
//! of the results themselves are in the platform crate (`documents`). On Linux
//! `tests/meaning.py` and `contract/file_tools.rs` cover the programs that do this
//! work.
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

#[test]
fn a_picture_changes_its_format_and_size() {
    let d = Desk::new();
    fs::write(d.at("ticket.png"), PICTURE).unwrap();
    let args = json!({"path":d.at("ticket.png"),"to":"jpg"});
    let said = d.quiet("convert_file", args.clone());
    assert!(said.contains("Converted ticket.png to"), "{said}");
    assert!(
        fs::read(d.at("ticket.jpg"))
            .unwrap()
            .starts_with(b"\xff\xd8")
    );
    // Nothing is replaced, and undo takes back only the new file.
    let taken = d.refused("convert_file", args);
    assert!(taken.contains("already exists"), "{taken}");
    d.undo();
    assert!(!d.at("ticket.jpg").exists() && d.at("ticket.png").exists());
    let unknown = json!({"path":d.at("ticket.png"),"to":"webp"});
    let unknown = d.refused("convert_file", unknown);
    assert!(unknown.contains("must be one of bmp, flac"), "{unknown}");

    let half = json!({"paths":[d.at("ticket.png")],"resize":"50%","rotate":-90});
    d.quiet("edit_images", half);
    let size = |name: &str| {
        let file = fs::read(d.at(name)).unwrap();
        let side = |at: usize| u32::from_be_bytes(file[at..at + 4].try_into().unwrap());
        (side(16), side(20))
    };
    let (width, height) = size("ticket.png");
    let (new_width, new_height) = size("ticket-edited.png");
    assert!(
        new_width.abs_diff(height / 2) < 2 && new_height.abs_diff(width / 2) < 2,
        "{width}x{height} became {new_width}x{new_height}"
    );
    fs::write(d.at("words.png"), "Not a picture").unwrap();
    let args = json!({"path":d.at("words.png"),"to":"jpg"});
    let failed = d.refused("convert_file", args);
    assert!(failed.contains("cannot read this picture"), "{failed}");
    let left: Vec<_> = fs::read_dir(&d.docs)
        .unwrap()
        .map(|item| item.unwrap().file_name().into_string().unwrap())
        .filter(|name| name.starts_with('.') || name == "words.jpg")
        .collect();
    assert!(left.is_empty(), "{left:?}");
}

#[test]
fn pages_are_saved_and_joined() {
    let d = Desk::new();
    fs::write(d.at("ticket.pdf"), PDF).unwrap();
    let args = |pages: &str, output: &str| json!({"action":"extract","path":d.at("ticket.pdf"),"pages":pages,"output":d.at(output)});
    d.quiet("pdf_pages", args("2", "second.pdf"));
    d.quiet("pdf_pages", args("1", "first.pdf"));
    let paths = [d.at("second.pdf"), d.at("first.pdf"), d.at("ticket.pdf")];
    let merge = json!({"action":"merge","paths":paths,"output":d.at("New/all.pdf")});
    let said = d.quiet("pdf_pages", merge);
    assert!(said.contains("Merged 3 PDFs into"), "{said}");
    let paths = json!({"paths":[d.at("New/all.pdf")]});
    let (status, shown) = d.daemon.send("POST", "/attachments/preview", &paths);
    let shown = shown.to_string();
    assert_eq!(status, 200, "{shown}");
    assert_eq!(shown.matches("Booking for Ana").count(), 2, "{shown}");
    let missing = d.refused("pdf_pages", args("3", "third.pdf"));
    assert!(missing.contains("has 2 pages"), "{missing}");
    assert!(!d.at("third.pdf").exists());
}

#[test]
fn a_song_changes_its_format() {
    let d = Desk::new();
    let samples = [0u8; 88_200];
    let size = samples.len() as u32;
    let mut song = b"RIFF".to_vec();
    song.extend((36 + size).to_le_bytes());
    song.extend(b"WAVEfmt \x10\0\0\0\x01\0\x01\0\x44\xac\0\0\x88\x58\x01\0\x02\0\x10\0data");
    song.extend(size.to_le_bytes());
    song.extend(samples);
    fs::write(d.at("song.wav"), song).unwrap();
    let args = json!({"path":d.at("song.wav"),"to":"mp3"});
    let used = d.daemon.tool(&d.model, "convert_file", &args, "deny");
    println!("{used:?}");
    if std::env::var_os("HAPPY_BOT_MEDIA_REQUIRED").is_none() && !used.ok {
        assert!(used.text.contains("no media features"), "{used:?}");
        println!("NOT CHECKED: this Windows has no media features");
        return;
    }
    assert!(used.ok && fs::metadata(d.at("song.mp3")).unwrap().len() > 1000);
}
