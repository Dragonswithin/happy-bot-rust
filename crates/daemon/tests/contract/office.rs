//! Office routes and file tools with fake suites, a fake `flatpak`, a fake
//! terminal and a fake `script`, all in the daemon's private `bin`.
//!
//! The install runs the reference terminal script through `bash`; the fake
//! `flatpak install` only logs. Files are written into a temporary
//! Documents folder and read back as zips; `xdg-open` is a logging fake.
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
