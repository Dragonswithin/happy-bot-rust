//! GUI control, typing consent, browser, notification and screen tools through
//! assistant turns, verified against the mock accessibility tree, portal and
//! notification server state (`desktop.rs` harness), and the Help background
//! note's window controls read from the same mock accessibility tree. A fake
//! `gio` records the application a gone notification falls back to.
use super::desktop::{accept, call, failed, ok, start};
use super::*;
use std::io::{BufRead, BufReader};

#[test]
fn gui_browser_screen_and_notifications_use_consent_and_readback() {
    let Some((model, d, desk)) = start() else {
        return;
    };
    let shot = ok(&call(
        &d,
        &model,
        "ui_snapshot",
        json!({"window":"Untitled — KWrite"}),
        None,
    ));
    assert!(
        shot.starts_with(
            "Window \"Untitled — KWrite\" (org.kde.kwrite), id {t1}: 5 visible control(s)."
        ),
        "{shot}"
    );
    assert!(shot.contains("\n  e2 push button \"Save\"\n"), "{shot}");
    assert!(!shot.contains("hunter2"));
    // gate.gui.click-save: the application wrote its file.
    let pressed = ok(&call(
        &d,
        &model,
        "ui_press",
        json!({"window":"kwrite","element":"Save"}),
        None,
    ));
    assert!(
        pressed.starts_with("push button \"Save\": press done."),
        "{pressed}"
    );
    assert_eq!(
        fs::read_to_string(d.root.path().join("saved.txt")).unwrap(),
        "saved by the app"
    );
    failed(&call(
        &d,
        &model,
        "ui_press",
        json!({"window":"kwrite","element":"Delete All"}),
        Some("deny"),
    ));
    assert!(
        !desk.read()["calls"]
            .as_array()
            .unwrap()
            .contains(&json!({"press":"delete"}))
    );
    let stale = failed(&call(
        &d,
        &model,
        "ui_press",
        json!({"window":"{x1}","element":"e1"}),
        None,
    ));
    assert!(
        stale.starts_with("e1 is not from a current snapshot of this window"),
        "{stale}"
    );
    let private = failed(&call(
        &d,
        &model,
        "ui_get_text",
        json!({"window":"kwrite","element":"Password"}),
        None,
    ));
    assert_eq!(private, "Password contents are private.");
    // gate.gui.type-address: consent, then the focused field holds the text.
    let typed = ok(&call(
        &d,
        &model,
        "type_text",
        json!({"window":"kwrite","text":"12 Main St"}),
        None,
    ));
    assert_eq!(typed, "Typed 10 characters into \"Untitled — KWrite\".");
    let s = desk.read();
    assert_eq!(s["kwin"]["active"], "{t1}");
    assert_eq!(
        s["atspi"][0]["children"][0]["children"][2]["text"],
        "12 Main St"
    );
    assert!(
        d.root
            .path()
            .join("config/happy-bot/keyboard-portal-token")
            .exists()
    );
    assert_eq!(
        ok(&call(
            &d,
            &model,
            "ui_get_text",
            json!({"window":"kwrite","element":"Address"}),
            None
        )),
        "12 Main St"
    );
    ok(&call(
        &d,
        &model,
        "ui_set_text",
        json!({"window":"kwrite","element":"Address","text":"Elm Road"}),
        None,
    ));
    assert_eq!(
        desk.read()["atspi"][0]["children"][0]["children"][2]["text"],
        "Elm Road"
    );
    ok(&call(
        &d,
        &model,
        "press_keys",
        json!({"window":"kwrite","keys":["ctrl+s"]}),
        None,
    ));
    let keys = desk.read()["portal"]["keys"].clone();
    assert!(
        keys.as_array()
            .unwrap()
            .ends_with(&[json!(0xFFE3), json!(115)]),
        "{keys}"
    );
    // A terminal gets typing that the shell classifier finds harmless without
    // asking; a risky command or a new line (Enter runs it) needs approval.
    assert_eq!(
        ok(&call(
            &d,
            &model,
            "type_text",
            json!({"window":"konsole","text":"ls -la"}),
            None,
        )),
        "Typed 6 characters into \"~ : bash — Konsole\"."
    );
    let sent = desk.read()["portal"]["keys"].as_array().unwrap().len();
    for risky in ["rm -rf ~/Documents", "ls -la\n"] {
        failed(&call(
            &d,
            &model,
            "type_text",
            json!({"window":"konsole","text":risky}),
            Some("deny"),
        ));
    }
    assert_eq!(
        desk.read()["portal"]["keys"].as_array().unwrap().len(),
        sent
    );
    // The browser's focused page field is a password: approval is asked, typing still refused.
    let refused = failed(&call(
        &d,
        &model,
        "type_text",
        json!({"window":"firefox","text":"secret"}),
        Some("allow"),
    ));
    assert_eq!(
        refused,
        "\"Account password\" is a password field, which is left to the user"
    );
    let tabs = ok(&call(&d, &model, "browser_tabs", json!({}), None));
    assert_eq!(
        tabs,
        "firefox window (id {f1}): 3 tabs\n  - Inbox - Mail (showing)\n  - YouTube - Cats\n  - YouTube - Dogs"
    );
    let page = ok(&call(&d, &model, "read_page", json!({}), None));
    assert_eq!(
        page,
        "Page: Inbox\nAddress: https://mail.example/inbox\n\nInbox\nTwo unread messages\n\nForm fields: Search mail, Account password (password fields are left to the user)"
    );
    let filled = ok(&call(
        &d,
        &model,
        "fill_form",
        json!({"fields":{"Search mail":"invoices","Account password":"x"}}),
        Some("allow"),
    ));
    assert_eq!(
        filled,
        "Filled Search mail; Account password is a password field, which is left to the user. Nothing was sent: the user checks the form and sends it."
    );
    assert_eq!(
        desk.read()["atspi"][1]["children"][0]["children"][6]["children"][1]["text"],
        "invoices"
    );
    assert_eq!(
        ok(&call(
            &d,
            &model,
            "switch_tab",
            json!({"title":"cats"}),
            None
        )),
        "Switched to the tab \"YouTube - Cats\"."
    );
    assert!(
        desk.read()["atspi"][1]["children"][0]["children"][2]["states"]
            .as_array()
            .unwrap()
            .contains(&json!("selected"))
    );
    let many = failed(&call(
        &d,
        &model,
        "close_tabs",
        json!({"title":"YouTube"}),
        None,
    ));
    assert!(many.starts_with("2 tabs match; pass all_matching"));
    let closed = ok(&call(
        &d,
        &model,
        "close_tabs",
        json!({"title":"YouTube","all_matching":true}),
        None,
    ));
    assert!(
        closed.starts_with("Closed 2 tabs: YouTube - Cats; YouTube - Dogs."),
        "{closed}"
    );
    assert_eq!(
        desk.read()["atspi"][1]["children"][0]["children"]
            .as_array()
            .unwrap()
            .len(),
        4
    );
    let found = ok(&call(
        &d,
        &model,
        "find_window_with_text",
        json!({"text":"invoices"}),
        None,
    ));
    assert_eq!(
        found,
        "id {f1}  firefox  \"Mozilla Firefox\"  (shows: invoices)"
    );
    let recent = ok(&call(
        &d,
        &model,
        "recent_notifications",
        json!({"hours":2}),
        None,
    ));
    assert!(
        recent
            .starts_with("In the last 2 h: 1 notification from 1 app.\nThunderbird (1):\n  [n1] "),
        "{recent}"
    );
    assert!(recent.ends_with("New mail: Invoice & receipt (buttons: Delete)\n2 more were already dismissed (include_dismissed lists them)."), "{recent}");
    failed(&call(
        &d,
        &model,
        "open_notification",
        json!({"id":"n1","button":"Delete"}),
        Some("deny"),
    ));
    assert!(desk.read()["notifications"]["invoked"].is_null());
    ok(&call(
        &d,
        &model,
        "open_notification",
        json!({"id":"n1"}),
        None,
    ));
    assert_eq!(
        desk.read()["notifications"]["invoked"],
        json!([[5, "default"]])
    );
    // A notification that is gone starts its app through the fuzzy
    // application matcher: the entry "kate" names org.kde.kate.desktop.
    let apps = d.root.path().join("data/applications");
    fs::create_dir_all(&apps).unwrap();
    fs::write(
        apps.join("org.kde.kate.desktop"),
        "[Desktop Entry]\nType=Application\nName=Kate\nGenericName=Text Editor\nExec=kate %U\n",
    )
    .unwrap();
    let log = d.root.path().join("gio.log");
    let gio = d.root.path().join("bin/gio");
    fs::write(
        &gio,
        format!("#!/bin/sh\nprintf '%s\\n' \"$*\" >>{}\n", log.display()),
    )
    .unwrap();
    fs::set_permissions(&gio, fs::Permissions::from_mode(0o700)).unwrap();
    let all = ok(&call(
        &d,
        &model,
        "recent_notifications",
        json!({"hours":2,"include_dismissed":true}),
        None,
    ));
    let id = all
        .lines()
        .find(|l| l.contains("Saved"))
        .and_then(|l| l.trim().strip_prefix('['))
        .and_then(|l| l.split(']').next())
        .unwrap_or_else(|| panic!("{all}"))
        .to_owned();
    assert_eq!(
        ok(&call(
            &d,
            &model,
            "open_notification",
            json!({"id":id}),
            None,
        )),
        "Started Kate. (the notification itself could no longer be opened, so its app was started)"
    );
    let deadline = Instant::now() + Duration::from_secs(5);
    while !log.exists() {
        assert!(Instant::now() < deadline, "gio was not run");
        thread::sleep(Duration::from_millis(20));
    }
    assert_eq!(
        fs::read_to_string(&log).unwrap(),
        format!("launch {}\n", apps.join("org.kde.kate.desktop").display())
    );
    assert_eq!(
        ok(&call(&d, &model, "selected_text", json!({}), None)),
        "highlighted words"
    );
    let saved = ok(&call(
        &d,
        &model,
        "take_screenshot",
        json!({"area":"window"}),
        None,
    ));
    let path = saved
        .strip_prefix("Saved the screenshot as ")
        .unwrap()
        .split(". To read")
        .next()
        .unwrap();
    assert!(
        path.starts_with(&format!(
            "{}/Pictures/Screenshots/Screenshot_",
            d.root.path().display()
        )),
        "{saved}"
    );
    assert_eq!(fs::read(path).unwrap(), b"PNG");
}

#[test]
fn help_note_lists_the_window_controls() {
    let Some((model, d, _desk)) = start() else {
        return;
    };
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .proxy(None)
        .timeout_global(Some(Duration::from_secs(30)))
        .build()
        .into();
    let res = agent
        .post(format!("http://{}/ask", d.addr()))
        .header("Authorization", format!("Bearer {}", d.token))
        .header("Content-Type", "application/json")
        .send(
            json!({"message":"How do I save this?","full_context":true,
                "about_window":{"app":"KWrite","class":"org.kde.kwrite","title":"Untitled — KWrite","window":"{t1}"}})
            .to_string(),
        )
        .unwrap();
    let (mut s, body) = accept(&model);
    let user = body["messages"]
        .as_array()
        .unwrap()
        .iter()
        .rev()
        .find(|m| m["role"] == "user")
        .unwrap()["content"]
        .to_string();
    assert!(
        user.contains("What the window shows (its controls):\\nWindow \\\"Untitled — KWrite\\\" (org.kde.kwrite), id {t1}: 5 visible control(s)."),
        "{user}"
    );
    assert!(user.contains("e2 push button \\\"Save\\\""), "{user}");
    assert!(!user.contains("hunter2"), "{user}");
    let row = json!({"choices":[{"delta":{"content":"Press Save."},"finish_reason":"stop"}]});
    write!(s, "data: {row}\r\n\r\ndata: [DONE]\r\n\r\n").unwrap();
    drop(s);
    BufReader::new(res.into_body().into_reader())
        .lines()
        .for_each(drop);
}
