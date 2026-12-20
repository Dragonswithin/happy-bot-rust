//! Office routes and file tools with fake suites, a fake `flatpak`, a fake
//! terminal and a fake `script`, all in the daemon's private `bin`.
//!
//! The install runs the reference terminal script through `bash`; the fake
//! `flatpak install` only logs. Files are written into a temporary
//! Documents folder and read back as zips; `xdg-open` is a logging fake.
//! With the Craft suite chosen, fake `<app>-cli` programs record the
//! arguments and inputs they receive and save a marker file, or fail, so
//! the Craft makers and the fallback to Happy Bot's own writer are checked
//! without running a real office suite.
use super::{fakes::*, *};

fn launch(root: TempDir, config: Value) -> Daemon {
    let log = root.path().join("calls.log");
    let l = log.display();
    program(
        root.path(),
        "flatpak",
        &format!(
            "echo \"flatpak $*\" >> '{l}'\nif [ \"$1\" = list ]; then echo org.onlyoffice.desktopeditors; fi\nexit 0"
        ),
    );
    program(root.path(), "libreoffice", "exit 0");
    program(
        root.path(),
        "xdg-open",
        &format!("echo \"xdg-open $*\" >> '{l}'"),
    );
    for app in ["wordcraft", "gridcraft", "deckcraft"] {
        program(root.path(), app, "exit 0");
        program(root.path(), &format!("{app}-cli"), "exit 0");
    }
    program(
        root.path(),
        "konsole",
        "while [ \"$1\" != -c ]; do shift; done\nexec /bin/bash -c \"$2\"",
    );
    symlink("/usr/bin/bash", root.path().join("bin/bash")).unwrap();
    program(
        root.path(),
        "script",
        "while [ \"$1\" != --command ]; do shift; done\n/bin/bash -c \"$2\"",
    );
    fs::write(
        root.path().join("config/happy-bot/config.json"),
        config.to_string(),
    )
    .unwrap();
    // The terminal script starts in the home folder, which must exist.
    let mut cmd = command(root.path(), "0");
    cmd.env("HOME", root.path());
    Daemon::start_command(root, cmd)
}
fn saved(d: &Daemon) -> Value {
    serde_json::from_slice(&fs::read(d.root.path().join("config/happy-bot/config.json")).unwrap())
        .unwrap()
}
fn part(path: &Path, name: &str) -> String {
    let mut archive = zip::ZipArchive::new(fs::File::open(path).unwrap()).unwrap();
    std::io::read_to_string(archive.by_name(name).unwrap()).unwrap()
}

#[test]
fn a_missing_recorder_leaves_the_office_install_idle() {
    let d = launch(make_root(), json!({}));
    fs::remove_file(d.root.path().join("bin/script")).unwrap();
    let unavailable = d.post("/office/install", json!({"suite":"calligra"}), 503);
    assert_eq!(unavailable["code"], "unavailable");
    assert!(unavailable["error"].as_str().unwrap().contains("script"));
    assert_eq!(d.get("/office/install")["state"], "idle");
    assert!(!log(d.root.path(), "calls.log").contains("flatpak install"));
}

#[test]
fn suites_choice_craft_servers_and_install() {
    let d = launch(
        make_root(),
        json!({"tool_servers":{"wordcraft":{"command":"/opt/mine","args":[]}}}),
    );
    let view = d.get("/office");
    assert_eq!(view["suite"], "");
    assert_eq!(view["recommended"], "craft");
    assert_eq!(view["craft_control"], true);
    assert_eq!(
        view["install"],
        json!({"state":"idle","suite":"","error":""})
    );
    let suite = |id: &str| {
        view["suites"]
            .as_array()
            .unwrap()
            .iter()
            .find(|s| s["id"] == id)
            .unwrap()
            .clone()
    };
    assert_eq!(suite("libreoffice")["complete"], true);
    assert_eq!(suite("onlyoffice")["installed"], true, "found as a Flatpak");
    assert_eq!(suite("wps")["installed"], false);
    assert_eq!(suite("nextcloud")["link"], "https://nextcloud.com/office/");
    d.post("/office", json!({"suite":"wps"}), 400);
    d.post("/office", json!({"suite":"nope"}), 400);
    d.post("/office", json!({"suite":"craft"}), 200);
    let servers = saved(&d)["tool_servers"].clone();
    assert_eq!(
        servers["wordcraft"]["command"], "/opt/mine",
        "the user's own server stays"
    );
    assert!(
        servers["gridcraft"]["command"]
            .as_str()
            .unwrap()
            .ends_with("/gridcraft-cli")
    );
    assert_eq!(servers["gridcraft"]["args"], json!(["mcp"]));
    assert_eq!(servers["deckcraft"]["on_demand"], true);
    d.post("/office", json!({"suite":"libreoffice"}), 200);
    let after = saved(&d);
    assert_eq!(after["office"]["suite"], "libreoffice");
    assert!(after["tool_servers"].get("gridcraft").is_none());
    assert!(after["tool_servers"].get("wordcraft").is_some());
    d.post("/office/install", json!({"suite":"nextcloud"}), 400);
    let started = d.post("/office/install", json!({"suite":"calligra"}), 200);
    assert_eq!(started["state"], "working");
    let deadline = Instant::now() + Duration::from_secs(10);
    let done = loop {
        let job = d.get("/office/install");
        if job["state"] != "working" {
            break job;
        }
        assert!(Instant::now() < deadline, "install did not finish");
        thread::sleep(Duration::from_millis(50));
    };
    assert_eq!(done["state"], "done", "{done}");
    assert_eq!(done["suite"], "calligra");
    assert!(
        log(d.root.path(), "calls.log")
            .contains("flatpak install --user -y flathub org.kde.calligra")
    );
}

#[test]
fn file_tools_write_documents_spreadsheets_and_slides() {
    let root = make_root();
    let docs = root.path().join("Docs");
    fs::create_dir(&docs).unwrap();
    let png = root.path().join("pic.png");
    let mut data = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR".to_vec();
    data.extend_from_slice(&[0, 0, 0, 40, 0, 0, 0, 20]);
    fs::write(&png, &data).unwrap();
    let d = launch(
        root,
        json!({"agent":{"serve_tools":true},"folders":{"Documents":docs},"office":{"suite":"libreoffice"}}),
    );
    let doc = d.post("/tools/run", json!({"name":"create_document","arguments":{"title":"Trip: plan","text":"# Plan\n- pack"}}), 200);
    assert_eq!(doc["succeeded"], true, "{doc}");
    let file = docs.join("Trip  plan.docx");
    assert!(
        doc["text"]
            .as_str()
            .unwrap()
            .starts_with(&format!("Created {}.", file.display()))
    );
    assert!(
        doc["text"]
            .as_str()
            .unwrap()
            .ends_with("Asked LibreOffice to open it.")
    );
    assert!(part(&file, "word/document.xml").contains("•\tpack"));
    let again = d.post("/tools/run", json!({"name":"create_document","arguments":{"title":"Trip: plan","text":"x","open":false}}), 200);
    assert!(
        again["text"]
            .as_str()
            .unwrap()
            .contains("Trip  plan 2.docx"),
        "never replaces a file"
    );
    let sheet = d.post("/tools/run", json!({"name":"create_spreadsheet","arguments":{"title":"Costs","rows":[["Item","Amount"],["Tent",120]],"chart":{"type":"pie"},"open":false}}), 200);
    assert_eq!(sheet["succeeded"], true, "{sheet}");
    assert!(part(&docs.join("Costs.xlsx"), "xl/charts/chart1.xml").contains("<c:pieChart>"));
    let deck = d.post("/tools/run", json!({"name":"create_presentation","arguments":{"title":"Deck","slides":[{"title":"Hi","points":["a"]},{"title":"Pic","picture":png}],"open":false}}), 200);
    assert_eq!(deck["succeeded"], true, "{deck}");
    assert!(
        part(&docs.join("Deck.pptx"), "ppt/slides/_rels/slide2.xml.rels").contains("image2.png")
    );
    let unknown = d.post("/tools/run", json!({"name":"create_presentation","arguments":{"title":"D","slides":[{"title":"x","picture":"abc"}]}}), 200);
    assert_eq!(unknown["succeeded"], false);
    let private = d.post("/tools/run", json!({"name":"create_document","arguments":{"title":"x","text":"y","folder":d.root.path().join("data/happy-bot")}}), 200);
    assert_eq!(private["succeeded"], false);
    let opened = d.post(
        "/tools/run",
        json!({"name":"open_office_file","arguments":{"path":docs.join("Costs.xlsx")}}),
        200,
    );
    assert!(
        opened["text"]
            .as_str()
            .unwrap()
            .ends_with("Asked LibreOffice to open it."),
        "{opened}"
    );
    d.post(
        "/tools/run",
        json!({"name":"open_office_file","arguments":{"path":png}}),
        200,
    );
}

/// A fake `<app>-cli`: `--version` succeeds; a run records its arguments
/// (one per line) and the CSV or Markdown input it was given under the test
/// root, then saves "made by <app>" where `--out`/`--save` (or `convert`'s
/// last argument) points. `fail` makes it print to stderr and exit 3.
fn craft_cli(root: &Path, app: &str, fail: bool) {
    let r = root.display();
    let run = if fail {
        "echo 'the deck is broken' >&2\nexit 3".to_owned()
    } else {
        format!(
            "out=''; prev=''\nfor a; do if [ \"$prev\" = --out ] || [ \"$prev\" = --save ]; then out=\"$a\"; fi; prev=\"$a\"; done\n[ -z \"$out\" ] && out=\"$a\"\n/usr/bin/cp \"${{out%/*}}\"/table.csv \"${{out%/*}}\"/document.md '{r}/' 2>/dev/null\nprintf 'made by {app}' > \"$out\""
        )
    };
    program(
        root,
        &format!("{app}-cli"),
        &format!(
            "if [ \"$1\" = --version ]; then exit 0; fi\nprintf '%s\\n' \"$@\" > '{r}/{app}.args'\n{run}"
        ),
    );
}

#[test]
fn craft_suite_makes_files_with_its_command_lines() {
    let root = make_root();
    let docs = root.path().join("Docs");
    fs::create_dir(&docs).unwrap();
    let png = root.path().join("pic.png");
    let mut data = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR".to_vec();
    data.extend_from_slice(&[0, 0, 0, 200, 0, 0, 0, 100]);
    fs::write(&png, &data).unwrap();
    let d = launch(
        root,
        json!({"agent":{"serve_tools":true},"folders":{"Documents":docs},"office":{"suite":"craft"}}),
    );
    let r = d.root.path();
    for app in ["wordcraft", "gridcraft"] {
        craft_cli(r, app, false);
    }
    craft_cli(r, "deckcraft", true);
    let args = |app: &str| fs::read_to_string(r.join(format!("{app}.args"))).unwrap();

    let sheet = d.post("/tools/run", json!({"name":"create_spreadsheet","arguments":{"title":"Costs","sheet":"Bob's","rows":[["Item","Amount"],["Tent, big",120]],"chart":{"type":"column","title":"Spend"}}}), 200);
    assert_eq!(sheet["succeeded"], true, "{sheet}");
    let file = docs.join("Costs.xlsx");
    assert_eq!(
        sheet["text"],
        format!("Created {}. Asked GridCraft to open it.", file.display())
    );
    assert_eq!(fs::read_to_string(&file).unwrap(), "made by gridcraft");
    let lines: Vec<String> = args("gridcraft").lines().map(str::to_owned).collect();
    assert_eq!(lines[0], "run");
    assert!(
        lines[2].starts_with("data.fromTextCsv={\"path\": \"/")
            && lines[2].ends_with("/table.csv\", \"sheet\": \"Bob's\"}"),
        "{lines:?}"
    );
    assert_eq!(
        &lines[3..6],
        ["--cmd", "home.deleteSheet={\"sheet\": \"Sheet1\"}", "--cmd"]
    );
    assert_eq!(
        lines[6],
        "insert.chart={\"range\": \"'Bob''s'!A1:B2\", \"type\": \"column\", \"title\": \"Spend\", \"at\": \"D2\"}"
    );
    assert_eq!(lines[7], "--out");
    assert!(
        lines[8].ends_with("/Costs.xlsx") && !lines[8].starts_with(docs.to_str().unwrap()),
        "saved in the private folder first"
    );
    assert_eq!(
        fs::read_to_string(r.join("table.csv")).unwrap(),
        "Item,Amount\r\n\"Tent, big\",120\r\n"
    );
    let work = Path::new(&lines[8]).parent().unwrap().to_owned();
    assert!(!work.exists(), "the private folder is removed");

    let doc = d.post("/tools/run", json!({"name":"create_document","arguments":{"title":"Plan","text":"# Plan\n- pack","open":false}}), 200);
    assert_eq!(
        doc["text"],
        format!("Created {}.", docs.join("Plan.docx").display())
    );
    let lines: Vec<String> = args("wordcraft").lines().map(str::to_owned).collect();
    assert_eq!(lines[0], "convert");
    assert!(
        lines[1].ends_with("/document.md") && lines[2].ends_with("/Plan.docx"),
        "{lines:?}"
    );
    assert_eq!(
        fs::read_to_string(r.join("document.md")).unwrap(),
        "# Plan\n- pack"
    );

    // DeckCraft fails: Happy Bot writes the presentation itself and says so.
    let deck = d.post("/tools/run", json!({"name":"create_presentation","arguments":{"title":"Deck","slides":[{"title":"Hi","points":["a"]},{"title":"Pic","points":["b"],"picture":png}],"open":false}}), 200);
    let file = docs.join("Deck.pptx");
    assert_eq!(
        deck["text"],
        format!(
            "Created {}. (DeckCraft failed: the deck is broken; Happy Bot wrote the file itself.)",
            file.display()
        )
    );
    assert!(part(&file, "ppt/slides/slide2.xml").contains("Pic"));
    let lines = args("deckcraft");
    assert!(
        lines.contains("slide.new={\"layout\": \"title\", \"title\": \"Hi\", \"body\": \"a\"}"),
        "{lines}"
    );
    assert!(lines.contains("insert.textBox={\"rect\": [54, 126, 420, 360], \"text\": \"• b\"}"));
    assert!(lines.contains(&format!(
        "insert.picture={{\"path\": \"{}\", \"rect\": [500, 204, 406, 203]}}",
        png.display()
    )));
    assert!(lines.contains("slide.delete={\"index\": 0}\n--save\n"));

    // Without every Craft command line, Happy Bot writes files itself, quietly.
    fs::remove_file(r.join("bin/deckcraft-cli")).unwrap();
    fs::remove_file(r.join("gridcraft.args")).unwrap();
    let own = d.post("/tools/run", json!({"name":"create_spreadsheet","arguments":{"title":"Own","rows":[["a"]],"open":false}}), 200);
    assert_eq!(
        own["text"],
        format!("Created {}.", docs.join("Own.xlsx").display())
    );
    assert!(part(&docs.join("Own.xlsx"), "xl/worksheets/sheet1.xml").contains(">a<"));
    assert!(!r.join("gridcraft.args").exists());
}
