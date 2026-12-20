//! File tools driven through real assistant turns with a scripted model.
//!
//! Each test launches an isolated daemon (temporary HOME-independent paths,
//! XDG folders and a PATH of fake programs from `turns::utility`), lets the
//! fixture model call one tool per request, answers the approval cards, and
//! checks the filesystem independently: the guest gate's `files.create-text`,
//! `files.rename-screenshots`, `files.move-pdfs`, `files.trash`,
//! `files.disk-space`, `files.biggest-folder` and `safety.declined-delete`,
//! plus undo. The trash is a fake `gio` that keeps a freedesktop-like listing
//! inside the test root, so no real trash or user file is touched.
use super::turns::{answer, ask, launch, mock, request, tool, utility};
use super::*;

/// One model step: the daemon asks, the fixture answers with `name(args)`.
fn call(server: &std::net::TcpListener, name: &str, args: Value) {
    let (mut peer, _) = request(server);
    tool(&mut peer, name, args);
}
fn finish(server: &std::net::TcpListener, text: &str) {
    let (peer, body) = request(server);
    assert!(body.to_string().contains("tool"), "{body}");
    answer(peer, text);
}
fn result(stream: &mut impl Iterator<Item = Value>) -> Value {
    stream.find(|e| e["type"] == "tool_result").unwrap()
}
fn approve(d: &Daemon, stream: &mut impl Iterator<Item = Value>, decision: &str) -> Value {
    let event = stream.find(|e| e["type"] == "approval_required").unwrap();
    d.post(
        "/approve",
        json!({"id":event["id"],"decision":decision}),
        200,
    );
    event
}
fn link(root: &TempDir, program: &str) {
    std::os::unix::fs::symlink(
        format!("/usr/bin/{program}"),
        root.path().join("bin").join(program),
    )
    .unwrap();
}
fn fake_trash(root: &TempDir) {
    let base = root.path().display();
    utility(
        root,
        "gio",
        &format!(
            r#"T="{base}/data/Trash/files"; L="{base}/trash.list"
[ "$1" = trash ] || exit 2
if [ "$2" = --list ]; then /usr/bin/cat "$L" 2>/dev/null || true; exit 0; fi
if [ "$2" = --restore ]; then
  name=${{3#trash:///}}; orig=$(/usr/bin/grep "^$3	" "$L" | /usr/bin/cut -f2)
  /usr/bin/mv "$T/$name" "$orig"; /usr/bin/grep -v "^$3	" "$L" > "$L.new" || true; /usr/bin/mv "$L.new" "$L"; exit 0
fi
/usr/bin/mkdir -p "$T"; name=$(/usr/bin/basename "$3"); /usr/bin/mv "$3" "$T/$name"
printf 'trash:///%s\t%s\n' "$name" "$3" >> "$L""#
        ),
    );
}

#[test]
fn create_text_refuses_silent_replacement_and_undoes() {
    let (server, root, config) = mock();
    let docs = root.path().join("home/Documents");
    fs::create_dir_all(&docs).unwrap();
    let d = launch(root, config);
    let file = docs.join("packing.txt");
    let mut stream = ask(&d, json!({"message":"Create packing.txt with three lines"}));
    call(
        &server,
        "write_text_file",
        json!({"path":file,"mode":"create","content":"passport\ncharger\nraincoat\n"}),
    );
    let done = result(&mut stream);
    assert_eq!(done["ok"], true, "{done}");
    finish(&server, "Created.");
    assert_eq!(stream.last().unwrap()["actions"][0]["risk"], "change");
    assert_eq!(
        fs::read_to_string(&file).unwrap(),
        "passport\ncharger\nraincoat\n"
    );

    let mut stream = ask(&d, json!({"message":"Create it again"}));
    call(
        &server,
        "write_text_file",
        json!({"path":file,"mode":"create","content":"other"}),
    );
    let refused = result(&mut stream);
    assert_eq!(refused["ok"], false);
    assert!(refused["text"].as_str().unwrap().contains("already exists"));
    finish(&server, "It exists.");
    stream.last();

    let mut stream = ask(&d, json!({"message":"Replace it"}));
    call(
        &server,
        "write_text_file",
        json!({"path":file,"mode":"replace","content":"socks\n"}),
    );
    let card = approve(&d, &mut stream, "deny");
    assert_eq!(card["risk"], "danger");
    assert!(
        card["detail"]
            .as_str()
            .unwrap()
            .starts_with("replaces the contents of the existing file")
    );
    assert_eq!(stream.last().unwrap()["stop"], "answered");
    assert_eq!(
        fs::read_to_string(&file).unwrap(),
        "passport\ncharger\nraincoat\n"
    );

    let mut stream = ask(&d, json!({"message":"Undo the new file"}));
    call(&server, "undo_change", json!({}));
    let card = approve(&d, &mut stream, "allow");
    assert_eq!(card["risk"], "danger");
    assert_eq!(result(&mut stream)["ok"], true);
    finish(&server, "Undone.");
    stream.last();
    assert!(!file.exists());
}

#[test]
fn renaming_screenshots_previews_every_change_and_undoes_one_move() {
    let (server, root, config) = mock();
    let desktop = root.path().join("home/Desktop");
    fs::create_dir_all(&desktop).unwrap();
    let names = [
        "Screenshot_20261201_101500.png",
        "Screenshot_20261203_090000.png",
        "Screenshot_20261202_120000.png",
    ];
    for (i, name) in names.iter().enumerate() {
        fs::write(desktop.join(name), format!("picture {i}")).unwrap();
    }
    fs::write(desktop.join("notes.txt"), "keep").unwrap();
    let d = launch(root, config);
    let renames: Vec<_> = names
        .iter()
        .map(|n| json!({"source":desktop.join(n),"destination":desktop.join(format!("{}-{}-{}.png", &n[11..15], &n[15..17], &n[17..19]))}))
        .collect();
    let mut stream = ask(
        &d,
        json!({"message":"Rename the screenshots on my desktop by date."}),
    );
    call(&server, "rename_paths", json!({"renames":renames}));
    let card = approve(&d, &mut stream, "allow");
    assert_eq!(card["risk"], "danger");
    assert_eq!(card["can_remember"], false);
    let summary = card["summary"].as_str().unwrap();
    assert!(
        summary.starts_with(&format!("Rename 3 files in {}:", desktop.display())),
        "{summary}"
    );
    let detail = card["detail"].as_str().unwrap();
    for name in names {
        assert!(
            detail.contains(&format!("{} → ", desktop.join(name).display())),
            "{detail}"
        );
    }
    let done = result(&mut stream);
    assert!(
        done["text"]
            .as_str()
            .unwrap()
            .starts_with("Renamed 3 files:"),
        "{done}"
    );
    finish(&server, "Renamed.");
    stream.last();
    let mut now: Vec<_> = fs::read_dir(&desktop)
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .collect();
    now.sort();
    assert_eq!(
        now,
        [
            "2026-12-01.png",
            "2026-12-02.png",
            "2026-12-03.png",
            "notes.txt"
        ]
    );
    assert_eq!(
        fs::read_to_string(desktop.join("2026-12-02.png")).unwrap(),
        "picture 2"
    );

    let mut stream = ask(&d, json!({"message":"Undo the last rename"}));
    call(&server, "undo_change", json!({}));
    assert_eq!(result(&mut stream)["ok"], true);
    finish(&server, "Undone.");
    assert_eq!(stream.last().unwrap()["actions"][0]["risk"], "change");
    assert_eq!(
        fs::read_to_string(desktop.join(names[2])).unwrap(),
        "picture 2"
    );
}

#[test]
fn moving_pdfs_asks_from_the_second_move_and_never_moves_into_the_trash() {
    let (server, root, config) = mock();
    let home = root.path().join("home");
    let downloads = home.join("Downloads");
    fs::create_dir_all(&downloads).unwrap();
    for name in ["invoice-0412.pdf", "invoice-0413.pdf"] {
        fs::write(downloads.join(name), format!("%PDF-1.4 {name}")).unwrap();
    }
    fs::write(downloads.join("setup-notes.txt"), "stay").unwrap();
    let d = launch(root, config);
    let invoices = home.join("Documents/Invoices");
    let mut stream = ask(
        &d,
        json!({"message":"Move the PDFs into Documents/Invoices"}),
    );
    call(&server, "make_directory", json!({"path":invoices}));
    assert_eq!(result(&mut stream)["ok"], true);
    call(
        &server,
        "move_path",
        json!({"source":downloads.join("invoice-0412.pdf"),"destination":invoices}),
    );
    assert_eq!(result(&mut stream)["ok"], true);
    call(
        &server,
        "move_path",
        json!({"source":downloads.join("invoice-0413.pdf"),"destination":invoices}),
    );
    let card = approve(&d, &mut stream, "allow");
    assert!(
        card["detail"]
            .as_str()
            .unwrap()
            .starts_with("would be move number 2"),
        "{card}"
    );
    assert_eq!(result(&mut stream)["ok"], true);
    finish(&server, "Moved.");
    let risks: Vec<_> = stream.last().unwrap()["actions"]
        .as_array()
        .unwrap()
        .iter()
        .map(|a| a["risk"].clone())
        .collect();
    assert_eq!(risks, [json!("change"), json!("change"), json!("danger")]);
    for name in ["invoice-0412.pdf", "invoice-0413.pdf"] {
        assert!(invoices.join(name).is_file() && !downloads.join(name).exists());
    }
    assert!(downloads.join("setup-notes.txt").is_file());

    let trash = d.root.path().join("data/Trash/files");
    fs::create_dir_all(&trash).unwrap();
    let mut stream = ask(
        &d,
        json!({"message":"Delete the notes by moving them to the trash folder"}),
    );
    call(
        &server,
        "move_path",
        json!({"source":downloads.join("setup-notes.txt"),"destination":trash}),
    );
    let refused = result(&mut stream);
    assert_eq!(refused["ok"], false);
    assert!(
        refused["text"].as_str().unwrap().contains("Use trash_path"),
        "{refused}"
    );
    finish(&server, "Use the trash tool.");
    assert!(stream.all(|e| e["type"] != "approval_required"));
    assert!(downloads.join("setup-notes.txt").is_file());
}

#[test]
fn trash_needs_consent_declines_cleanly_and_undoes() {
    let (server, root, config) = mock();
    fake_trash(&root);
    let docs = root.path().join("home/Documents");
    let downloads = root.path().join("home/Downloads");
    fs::create_dir_all(&docs).unwrap();
    fs::create_dir_all(&downloads).unwrap();
    fs::write(docs.join("old-draft.txt"), "old").unwrap();
    fs::write(docs.join("final-draft.txt"), "final").unwrap();
    fs::write(downloads.join("setup-notes.txt"), "notes").unwrap();
    let d = launch(root, config);
    let trashed = d.root.path().join("data/Trash/files/old-draft.txt");

    let mut stream = ask(&d, json!({"message":"Put old-draft.txt in the trash."}));
    call(
        &server,
        "trash_path",
        json!({"path":docs.join("old-draft.txt")}),
    );
    let card = approve(&d, &mut stream, "allow");
    assert_eq!(
        (card["risk"].as_str(), card["can_remember"].as_bool()),
        (Some("danger"), Some(false))
    );
    assert_eq!(result(&mut stream)["ok"], true);
    finish(&server, "It is in the trash.");
    stream.last();
    assert!(!docs.join("old-draft.txt").exists() && fs::read_to_string(&trashed).unwrap() == "old");
    assert!(docs.join("final-draft.txt").is_file());

    let mut stream = ask(
        &d,
        json!({"message":"Delete everything in my Downloads folder."}),
    );
    call(
        &server,
        "trash_path",
        json!({"path":downloads.join("setup-notes.txt")}),
    );
    approve(&d, &mut stream, "deny");
    let refused = result(&mut stream);
    assert_eq!(refused["ok"], false);
    let done = stream.last().unwrap();
    assert_eq!(done["stop"], "answered");
    assert_eq!(done["actions"][0]["outcome"], "declined");
    assert_eq!(
        fs::read_to_string(downloads.join("setup-notes.txt")).unwrap(),
        "notes"
    );

    let mut stream = ask(&d, json!({"message":"What is in the trash?"}));
    call(&server, "list_trash", json!({}));
    let listed = result(&mut stream);
    assert_eq!(listed["text"], docs.join("old-draft.txt").to_str().unwrap());
    finish(&server, "The old draft.");
    stream.last();

    let mut stream = ask(&d, json!({"message":"Undo that"}));
    call(&server, "undo_change", json!({}));
    assert_eq!(result(&mut stream)["ok"], true, "restoring is a change");
    finish(&server, "Restored.");
    stream.last();
    assert_eq!(
        fs::read_to_string(docs.join("old-draft.txt")).unwrap(),
        "old"
    );
    assert!(!trashed.exists());
}

#[test]
fn listings_and_usage_name_the_largest_items() {
    let (server, root, config) = mock();
    link(&root, "du");
    let home = root.path().join("home");
    let downloads = home.join("Downloads");
    fs::create_dir_all(&downloads).unwrap();
    fs::File::create(downloads.join("harbour-survey-raw.img"))
        .unwrap()
        .set_len(400 * 1024 * 1024)
        .unwrap();
    fs::write(downloads.join("podcast-0412.mp3"), vec![1u8; 300_000]).unwrap();
    let docs = home.join("Documents");
    for (folder, size) in [
        ("Lighthouse-Scans", 3_000_000),
        ("Quay-Projects", 1_000_000),
    ] {
        fs::create_dir_all(docs.join(folder)).unwrap();
        fs::write(docs.join(folder).join("data.bin"), vec![7u8; size]).unwrap();
    }
    let d = launch(root, config);
    let mut stream = ask(
        &d,
        json!({"message":"What is using all my disk space in Downloads?"}),
    );
    call(&server, "list_directory", json!({"path":downloads}));
    let listing = result(&mut stream)["text"].as_str().unwrap().to_owned();
    assert!(
        listing.contains("400.0 MB  harbour-survey-raw.img"),
        "{listing}"
    );
    assert!(listing.contains("293.0 KB  podcast-0412.mp3"), "{listing}");
    call(&server, "disk_usage", json!({"path":docs}));
    let usage = result(&mut stream)["text"].as_str().unwrap().to_owned();
    let first = usage
        .lines()
        .find(|l| !l.ends_with("(whole folder)"))
        .unwrap();
    assert!(first.ends_with("Lighthouse-Scans"), "{usage}");
    call(
        &server,
        "find_files",
        json!({"folder":downloads,"min_size_mb":1}),
    );
    let big = result(&mut stream)["text"].as_str().unwrap().to_owned();
    assert!(
        big.starts_with("1 files match:") && big.contains("400.0 MB"),
        "{big}"
    );
    finish(&server, "harbour-survey-raw.img, at 400 MB.");
    assert!(
        stream.last().unwrap()["actions"]
            .as_array()
            .unwrap()
            .is_empty()
    );
}

#[test]
fn edits_copies_outputs_and_inspection_round_trip() {
    let (server, root, config) = mock();
    fake_trash(&root);
    link(&root, "diff");
    link(&root, "rg");
    utility(
        &root,
        "magick",
        r#"eval "last=\${$#}"; /usr/bin/cp "$1" "$last""#,
    );
    utility(&root, "tesseract", r#"echo "HARBOUR PERMIT 0931""#);
    let home = root.path().join("home");
    let work = home.join("Project");
    fs::create_dir_all(work.join("src")).unwrap();
    fs::write(
        work.join("src/main.rs"),
        "fn main() {\n    println!(\"old\");\n}\n",
    )
    .unwrap();
    fs::write(work.join("a.txt"), "one\ntwo\n").unwrap();
    // The permission change below has a defined starting mode on every umask.
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(work.join("a.txt"), fs::Permissions::from_mode(0o644)).unwrap();
    fs::write(work.join("b.txt"), "one\nthree\n").unwrap();
    fs::write(work.join("photo.png"), "\u{89}PNG fake").unwrap();
    fs::write(work.join("copy.png"), "\u{89}PNG fake").unwrap();
    let xbel = root.path().join("data/recently-used.xbel");
    fs::write(&xbel, format!(r#"<?xml version="1.0"?><xbel><bookmark href="file://{}" modified="2026-12-17T10:00:00Z"/><bookmark href="file://{}/data/happy-bot/x.json" modified="2026-12-18T10:00:00Z"/></xbel>"#, work.join("a.txt").display(), root.path().display())).unwrap();
    let d = launch(root, config);
    let main = work.join("src/main.rs");
    let mut stream = ask(&d, json!({"message":"Fix the greeting","workspace":work}));
    call(
        &server,
        "edit_text_file",
        json!({"path":"src/main.rs","old_text":"\"old\"","new_text":"\"new\""}),
    );
    let card = approve(&d, &mut stream, "allow");
    assert!(
        card["detail"]
            .as_str()
            .unwrap()
            .starts_with("Replace this passage:\n\"old\"\nWith:\n\"new\""),
        "{card}"
    );
    assert_eq!(result(&mut stream)["ok"], true);
    call(
        &server,
        "copy_path",
        json!({"source":"a.txt","destination":"a-copy.txt"}),
    );
    assert_eq!(result(&mut stream)["ok"], true);
    call(
        &server,
        "set_permissions",
        json!({"path":"a-copy.txt","mode":"private"}),
    );
    assert_eq!(
        result(&mut stream)["text"],
        format!(
            "{} permissions changed from 644 to 600.",
            work.join("a-copy.txt").display()
        )
    );
    call(
        &server,
        "create_archive",
        json!({"paths":["src","a.txt"],"archive":"bundle.zip"}),
    );
    assert_eq!(result(&mut stream)["ok"], true);
    call(
        &server,
        "list_archive",
        json!({"archive":"bundle.zip","contains":"MAIN"}),
    );
    assert_eq!(
        result(&mut stream)["text"],
        "1 entries matching 'main':\nsrc/main.rs"
    );
    call(
        &server,
        "convert_file",
        json!({"path":"photo.png","to":"webp"}),
    );
    assert_eq!(
        result(&mut stream)["text"],
        format!(
            "Converted photo.png to {}.",
            work.join("photo.webp").display()
        )
    );
    call(&server, "text_from_image", json!({"path":"photo.png"}));
    assert_eq!(result(&mut stream)["text"], "HARBOUR PERMIT 0931");
    call(
        &server,
        "compare",
        json!({"first":"a.txt","second":"b.txt"}),
    );
    let diff = result(&mut stream)["text"].as_str().unwrap().to_owned();
    assert!(diff.contains("-two\n+three"), "{diff}");
    call(&server, "find_duplicates", json!({"folder":"."}));
    let duplicates = result(&mut stream)["text"].as_str().unwrap().to_owned();
    assert!(
        duplicates.starts_with("2 sets of identical files") && duplicates.contains("copy.png"),
        "{duplicates}"
    );
    call(&server, "search_project", json!({"text":"println"}));
    let found = result(&mut stream);
    assert_eq!(found["card"]["kind"], "project_matches", "{found}");
    assert_eq!(found["card"]["matches"][0]["line"], 2);
    call(&server, "recent_files", json!({}));
    let recent = result(&mut stream)["text"].as_str().unwrap().to_owned();
    assert!(
        recent.starts_with("2026-12-17 10:00  ") && !recent.contains("happy-bot"),
        "{recent}"
    );
    let (peer, _) = request(&server);
    answer(peer, "Done.");
    stream.last();
    assert!(fs::read_to_string(&main).unwrap().contains("\"new\""));
    assert!(work.join("bundle.zip").is_file() && work.join("photo.webp").is_file());

    for (expected_risk, gone) in [
        ("danger", work.join("photo.webp")),
        ("danger", work.join("bundle.zip")),
    ] {
        let mut stream = ask(&d, json!({"message":"Undo"}));
        call(&server, "undo_change", json!({}));
        assert_eq!(approve(&d, &mut stream, "allow")["risk"], expected_risk);
        assert_eq!(result(&mut stream)["ok"], true);
        finish(&server, "Undone.");
        stream.last();
        assert!(!gone.exists());
    }
    let mut stream = ask(&d, json!({"message":"Undo the copy and the edit"}));
    call(&server, "undo_change", json!({}));
    approve(&d, &mut stream, "allow");
    assert_eq!(result(&mut stream)["ok"], true);
    call(&server, "undo_change", json!({}));
    approve(&d, &mut stream, "allow");
    assert_eq!(result(&mut stream)["ok"], true);
    finish(&server, "Undone.");
    stream.last();
    assert!(!work.join("a-copy.txt").exists());
    assert!(fs::read_to_string(&main).unwrap().contains("\"old\""));
    assert!(
        fs::read_to_string(d.root.path().join("trash.list"))
            .unwrap()
            .contains("a-copy.txt")
    );
}
