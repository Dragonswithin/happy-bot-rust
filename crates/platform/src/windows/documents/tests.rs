//! Checks of the document parts on a real Windows: what they read, and what they
//! make is read again. `pictures.rs`, `media.rs` and `read.rs` have no other way
//! to be checked than with files, which are made here or lie in `tests/fixtures`.
use super::*;

/// A PDF file with these lines on its pages, in letters of this size.
pub(super) fn pdf(size: usize, pages: &[&[&str]]) -> Vec<u8> {
    let kids: Vec<_> = (0..pages.len())
        .map(|i| format!("{} 0 R", 4 + 2 * i))
        .collect();
    let mut objects = vec![
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        format!(
            "<< /Type /Pages /Kids [{}] /Count {} >>",
            kids.join(" "),
            pages.len()
        )
        .into(),
        b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>"
            .to_vec(),
    ];
    for (i, lines) in pages.iter().enumerate() {
        objects.push(
            format!(
                "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 595 842] /Contents {} 0 R \
                 /Resources << /Font << /F1 3 0 R >> >> >>",
                5 + 2 * i
            )
            .into(),
        );
        let mut drawn = format!("BT /F1 {size} Tf 60 760 Td {} TL\n", size * 5 / 4).into_bytes();
        for line in *lines {
            drawn.push(b'(');
            // The characters used here have the same number in this encoding.
            drawn.extend(line.chars().map(|c| c as u8));
            drawn.extend(b") Tj T*\n");
        }
        drawn.extend(b"ET");
        let mut object = format!("<< /Length {} >>\nstream\n", drawn.len()).into_bytes();
        object.extend(drawn);
        object.extend(b"\nendstream");
        objects.push(object);
    }
    let mut file = b"%PDF-1.4\n".to_vec();
    let mut places = String::new();
    for (i, object) in objects.iter().enumerate() {
        places += &format!("{:010} 00000 n \n", file.len());
        file.extend(format!("{} 0 obj\n", i + 1).into_bytes());
        file.extend(object);
        file.extend(b"\nendobj\n");
    }
    let (count, end) = (objects.len() + 1, file.len());
    file.extend(
        format!(
            "xref\n0 {count}\n0000000000 65535 f \n{places}trailer\n<< /Size {count} /Root 1 0 R >>\nstartxref\n{end}\n%%EOF\n"
        )
        .into_bytes(),
    );
    file
}

#[test]
fn the_text_and_the_writing_on_a_page_are_read() {
    let file = pdf(
        24,
        &[
            &["The invoice number is 48213.", "Grüße aus Köln"],
            &[],
            &["Second letter about the garden"],
        ],
    );
    let whole = read_part(Part::Text, &file).unwrap();
    let pages: Vec<_> = whole.split('\x0c').map(str::trim).collect();
    assert_eq!(pages.len(), 4, "{whole:?}");
    assert!(pages[0].contains("invoice number is 48213") && pages[0].contains("Grüße aus Köln"));
    assert_eq!((pages[1], pages[3]), ("", ""));
    assert!(pages[2].contains("about the garden"));

    let seen = |number| read_part(Part::Page(number), &file);
    assert!(seen(1).unwrap().contains("48213"));
    assert_eq!(seen(2).unwrap().trim(), "");
    assert!(seen(3).unwrap().contains("garden"));
    assert!(seen(4).is_err() && seen(0).is_err());
    let one = pdf(24, &[&["The invoice number is 48213."]]);
    let picture = pictures::convert(&one, Format::Png).unwrap();
    let picture = read_part(Part::Picture, &picture).unwrap();
    assert!(picture.contains("invoice number is 48213"));
}

#[test]
fn a_long_page_is_read_to_its_end() {
    let lines: Vec<_> = (0..150)
        .map(|n| format!("Line {n} {}", "of a page with very small print ".repeat(5)))
        .collect();
    let lines: Vec<_> = lines.iter().map(String::as_str).collect();
    let whole = read_part(Part::Text, &pdf(4, &[&lines, &["The end"]])).unwrap();
    println!("{} characters", whole.len());
    assert_eq!(whole.matches("very small print").count(), 150 * 5);
    assert!(whole.contains("Line 149"));
    assert_eq!(whole.matches('\x0c').count(), 2);
}

#[test]
fn a_damaged_file_is_an_error() {
    let file = pdf(24, &[&["Words"]]);
    for part in [Part::Text, Part::Page(1), Part::Picture] {
        for damaged in [&b"nothing"[..], &file[..40], b""] {
            let read = read_part(part, damaged);
            println!("{part:?} of {} bytes: {read:?}", damaged.len());
            assert!(read.is_err());
        }
    }
}

#[test]
fn arguments_come_back_as_the_part() {
    for part in [Part::Text, Part::Page(12), Part::Picture] {
        assert_eq!(wanted(&arguments(part)[1..]), Some(part));
    }
    assert_eq!(wanted(&["page".into(), "-1".into()]), None);
}

fn made(job: Job, name: &str) -> io::Result<Vec<u8>> {
    let folder = tempfile::tempdir().unwrap();
    let target = folder.path().join(name);
    let order = order(&job, &target).unwrap();
    let (job, target): (Job, PathBuf) = serde_json::from_slice(&order).unwrap();
    make(&job, &target)?;
    // What is there already stays.
    assert!(make(&job, &target).is_err());
    fs::read(&target)
}
#[test]
fn pages_are_joined_in_the_wanted_order() {
    let folder = tempfile::tempdir().unwrap();
    let place = |name: &str, bytes: &[u8]| {
        let path = folder.path().join(name);
        fs::write(&path, bytes).unwrap();
        path
    };
    let first = place("one.pdf", &pdf(24, &[&["Alpha"], &["Beta"], &["Gamma"]]));
    let second = place("two.pdf", &pdf(18, &[&["Delta"]]));
    let join = |numbers: Option<Vec<u32>>| {
        let parts = vec![
            Pages {
                source: first.clone(),
                numbers,
            },
            Pages {
                source: second.clone(),
                numbers: None,
            },
        ];
        made(Job::Pages(parts), "joined.pdf")
    };
    let text = |file: &[u8]| {
        let text = read_part(Part::Text, file).unwrap();
        text.replace(' ', "").replace('\x0c', "|")
    };
    assert_eq!(text(&join(None).unwrap()), "Alpha|Beta|Gamma|Delta|");
    let some = join(Some(vec![3, 1])).unwrap();
    assert_eq!(text(&some), "Gamma|Alpha|Delta|");
    assert!(
        read_part(Part::Page(1), &some).unwrap().contains("Gamma"),
        "the page can also be seen"
    );
    let missing = join(Some(vec![4])).unwrap_err().to_string();
    assert!(missing.contains("one.pdf has 3 pages"), "{missing}");
    let words = Pages {
        source: place("words.pdf", b"words"),
        numbers: None,
    };
    let refused = made(Job::Pages(vec![words]), "x.pdf").unwrap_err();
    assert!(
        refused.to_string().contains("words.pdf is not"),
        "{refused}"
    );
}

#[test]
fn a_picture_becomes_a_page_that_can_be_read() {
    let folder = tempfile::tempdir().unwrap();
    let source = folder.path().join("one.pdf");
    fs::write(&source, pdf(24, &[&["The invoice number is 48213."]])).unwrap();
    let to = |source: &Path, to| {
        let source = source.to_owned();
        made(Job::Picture { source, to }, "made")
    };
    let photo = folder.path().join("photo.jpg");
    fs::write(&photo, to(&source, Format::Jpeg).unwrap()).unwrap();
    let page = to(&photo, Format::Pdf).unwrap();
    assert!(read_part(Part::Page(1), &page).unwrap().contains("48213"));
    assert_eq!(document(&page).unwrap().PageCount().unwrap(), 1);
    fs::write(&source, pdf(24, &[&["One"], &["Two"]])).unwrap();
    let several = to(&source, Format::Png).unwrap_err().to_string();
    assert!(several.contains("2 pages"), "{several}");
}
