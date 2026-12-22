//! Installed applications with their own tool server (`app_servers`): a fake
//! application, `sketch`, whose `sketch-cli mcp` keeps one open drawing in
//! memory the way the Craft apps do, is found, added and used through
//! assistant turns with the real sandbox. Skipped, with a note, without
//! bubblewrap or Python.
use super::app_tools::{Step, script, start, turn};
use super::*;

const APP: &str = r#"
import json, os, sys
if "--help" in sys.argv:
    if "mcp" in sys.argv: print("  --automation-read-root DIR\n  --automation-write-root DIR")
    else: print("Usage: sketch-cli COMMAND\n\nCommands:\n  mcp    Serve tools for AI programs")
    sys.exit()
print("sketch: ready", file=sys.stderr)
roots = sys.argv[2:]
drawing = opened = None
def run(name, a):
    global drawing, opened
    if name == "new": drawing = []; return "opened"
    if name == "open_file": opened = a["path"]; drawing = open(opened).read().split(","); return "opened"
    if name == "run": a = {"path": opened}
    if name == "die": os._exit(3)
    if name == "roots": return " ".join([*roots, *(os.environ.get(n, "") for n in ("SKETCH_LIMIT", "SKETCH_KEY", "OUTSIDE"))])
    if name == "read": return open(a["place"].replace("CONFIG", os.environ["XDG_CONFIG_HOME"])).read()
    if drawing is None: raise ValueError("no drawing open")
    if name == "draw": drawing.append(a["shape"]); return "%d shapes" % len(drawing)
    with open(a.get("path") or opened, "w") as f: f.write(",".join(drawing))
    return "saved"
for line in sys.stdin:
    m = json.loads(line)
    if "id" not in m: continue
    if m["method"] == "initialize": r = {"protocolVersion": "2025-06-18", "capabilities": {}, "instructions": "Call new first."}
    elif m["method"] == "tools/list": r = {"tools": [{"name": n, "description": n, "inputSchema": {"type": "object", "properties": {}}} for n in ("new", "open_file", "draw", "save", "run", "die", "roots", "read")]}
    else:
        try: r = {"content": [{"type": "text", "text": run(m["params"]["name"], m["params"]["arguments"])}]}
        except Exception as e: r = {"isError": True, "content": [{"type": "text", "text": str(e)}]}
    print(json.dumps({"jsonrpc": "2.0", "id": m["id"], "result": r}), flush=True)
"#;

fn use_app(tool: &str, arguments: Value) -> Value {
    json!({"app":"sketch","tool":tool,"arguments":arguments})
}
#[test]
fn an_installed_app_is_found_and_keeps_its_document_between_turns() {
    let python = Path::new("/usr/bin/python3");
    if !Path::new("/usr/bin/bwrap").exists() || !python.exists() {
        eprintln!("Skipping application tool servers: bubblewrap or python3 is missing.");
        return;
    }
    let root = make_root();
    let r = root.path().to_owned();
    script(&r, "sketch", "exit 1");
    script(&r, "plain", "exit 1");
    // Another program's command line, without tools, is not offered.
    script(&r, "plain-cli", "echo 'Commands: convert'");
    fs::write(
        r.join("bin/sketch-cli"),
        format!("#!{} -I{APP}", python.display()),
    )
    .unwrap();
    fs::set_permissions(r.join("bin/sketch-cli"), fs::Permissions::from_mode(0o700)).unwrap();
    fs::create_dir_all(r.join("share/applications")).unwrap();
    for (id, name) in [("sketch", "Sketch Pad"), ("plain", "Plain")] {
        fs::write(
            r.join(format!("share/applications/{id}.desktop")),
            format!("[Desktop Entry]\nType=Application\nName={name}\nComment=Draw simple shapes\nIcon=sketch-icon\nExec={}/bin/{id} %U\n", r.display()),
        )
        .unwrap();
    }
    let (d, model) = start(root, &[("OUTSIDE", "leaked".into())]);
    let found = d.post("/tools/scan", json!({}), 200)["servers"].clone();
    let apps = found.as_array().unwrap();
    assert_eq!(apps.len(), 1, "{found}");
    for (key, value) in [
        ("name", "sketch"),
        ("title", "Sketch Pad"),
        ("icon", "sketch-icon"),
        ("kind", "app"),
    ] {
        assert_eq!(apps[0][key], value);
    }
    let body = json!({"name":"sketch","source_path":apps[0]["source_path"],"launch_id":apps[0]["launch_id"]});
    let mut stale = body.clone();
    stale["launch_id"] = json!("0");
    d.post("/tools/import", stale, 400);
    let saved = d.post("/tools/import", body, 200)["settings"]["tool_servers"]["sketch"].clone();
    assert_eq!(saved["args"], json!(["mcp"]));
    assert_eq!(
        (&saved["on_demand"], &saved["approve_each_call"]),
        (&json!(true), &json!(false))
    );
    assert_eq!(saved["description"], "Sketch Pad: Draw simple shapes");
    assert_eq!(d.post("/tools/scan", json!({}), 200)["servers"], json!([]));

    let step = |tool: &str, args: Value, decision| {
        let (rows, _) = turn(
            &d,
            &model,
            &[Step("use_app_tool", use_app(tool, args), decision)],
        );
        (
            rows[0]["ok"] == true,
            rows[0]["text"].as_str().unwrap().to_owned(),
        )
    };
    let (rows, _) = turn(
        &d,
        &model,
        &[Step("list_app_tools", json!({"app":"sketch"}), None)],
    );
    let listed = rows[0]["text"].as_str().unwrap();
    assert!(
        listed.contains("\"guide\": \"Call new first.\""),
        "{listed}"
    );

    // One open drawing across separate turns, saved where the user keeps files.
    assert_eq!(
        step("draw", json!({"shape":"dot"}), None),
        (false, "no drawing open".into())
    );
    assert!(step("new", json!({}), None).0);
    assert_eq!(step("draw", json!({"shape":"dot"}), None).1, "1 shapes");
    assert_eq!(step("draw", json!({"shape":"box"}), None).1, "2 shapes");
    assert_eq!(step("save", json!({"path":"drawing.txt"}), None).1, "saved");
    let file = r.join("home/drawing.txt");
    assert_eq!(fs::read_to_string(&file).unwrap(), "dot,box");
    // Replacing it needs the user, also by a path relative to the home folder.
    fs::write(&file, "mine").unwrap();
    for path in ["drawing.txt", "~/drawing.txt"] {
        assert!(!step("save", json!({"path":path}), Some("deny")).0);
    }
    // Opening it does not ask. Writing back to it does, however it is asked for.
    assert_eq!(
        step("open_file", json!({"path":"drawing.txt"}), None).1,
        "opened"
    );
    assert_eq!(step("draw", json!({"shape":"dot"}), None).1, "2 shapes");
    for (tool, args) in [("save", json!({})), ("run", json!({"command":"file.save"}))] {
        assert!(!step(tool, args, Some("deny")).0, "{tool}");
    }
    assert_eq!(fs::read_to_string(&file).unwrap(), "mine");
    assert_eq!(step("save", json!({}), Some("allow")).1, "saved");
    assert_eq!(fs::read_to_string(&file).unwrap(), "mine,dot");

    // The app is confined to the home folder and gets no other environment.
    let home = r.join("home").display().to_string();
    let roots = step("roots", json!({}), None).1;
    assert_eq!(
        roots.trim(),
        format!("--automation-read-root {home} --automation-write-root {home}")
    );
    // Happy Bot's own settings are refused by name and hidden from the app.
    let private = r.join("config/happy-bot/config.json").display().to_string();
    assert!(!step("read", json!({"place":private}), Some("allow")).0);
    let hidden = step(
        "read",
        json!({"place":"CONFIG/happy-bot/config.json"}),
        None,
    );
    assert!(
        !hidden.0 && !hidden.1.contains("Secret-Model-Key"),
        "{hidden:?}"
    );

    // An app that ends is started again, and the model is told what that lost.
    let ended = step("die", json!({}), None);
    assert!(
        !ended.0 && ended.1.contains("Sketch Pad closed unexpectedly"),
        "{ended:?}"
    );
    let again = step("new", json!({}), None).1;
    assert!(
        again.starts_with("(The app was started again") && again.ends_with("opened"),
        "{again}"
    );
    assert_eq!(step("draw", json!({"shape":"dot"}), None).1, "1 shapes");

    // Changed settings start a new session with them. A plain number among
    // them is no secret: requests and replies may hold it.
    let set = |variables: Value| {
        let mut settings = d.get("/settings")["settings"].clone();
        settings["tool_servers"]["sketch"]["env"] = variables;
        d.save(settings, 200);
    };
    set(json!({"SKETCH_LIMIT":"200"}));
    let plain = step("roots", json!({"width":"200"}), None);
    assert!(plain.0 && plain.1.trim().ends_with(" 200"), "{plain:?}");
    set(json!({"SKETCH_LIMIT":"200","SKETCH_KEY":"Secret-Sketch-Key"}));
    // The app received the value: its reply repeats it, so the reply is withheld.
    assert_eq!(
        step("roots", json!({}), None),
        (false, "The result contains protected data.".into())
    );
}
