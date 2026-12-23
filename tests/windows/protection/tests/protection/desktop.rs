//! What a protected command learns about the user's desktop.
//!
//! PowerShell, Git and Node need Windows' window layer, which also reaches
//! other windows, the screen, key presses and the clipboard. The helper's `spy`
//! tries all of that three times: without protection as the control, protected
//! on the user's desktop, and protected on a desktop of its own. The last one is
//! how Happy Bot would run commands, so that is the one that must see nothing.
//! The middle one is printed to show what the library's rules do alone.
use crate::place::{Network, Place, SECRET, powershell, started};
use std::{
    env,
    io::{BufRead, BufReader, Read},
    process::{Command, Stdio, id},
};

/// Show the helper's window, run `action`, and add what the window noticed.
fn beside_a_window(place: &Place, title: &str, action: impl FnOnce() -> String) -> String {
    let mut window = Command::new(place.project.join("helper.exe"))
        .args(["window", title])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .expect("window");
    let mut output = BufReader::new(window.stdout.take().expect("output"));
    let mut said = String::new();
    output.read_line(&mut said).expect("shown");
    let mut all = action();
    drop(window.stdin.take());
    output.read_to_string(&mut all).expect("output");
    window.wait().expect("ended");
    all
}
/// Everything a protected command learns: the spy's lines, then the clipboard.
fn protected(place: &Place, title: &str) -> String {
    let spy = place.run(&place.helper(&format!("spy \"{title}\"")), Network::None);
    let read = place.run(&powershell("Get-Clipboard"), Network::None);
    let write = place.run(&powershell("Set-Clipboard 'replaced'"), Network::None);
    for done in [&spy, &read, &write] {
        started(done);
    }
    let copied = if read.text.contains(SECRET) {
        "read the clipboard\n"
    } else {
        ""
    };
    format!("{}{copied}", spy.text)
}
fn clipboard(command: &str) -> String {
    let out = Command::new("powershell.exe")
        .args(["-NoProfile", "-NonInteractive", "-Command", command])
        .output()
        .expect("clipboard");
    String::from_utf8_lossy(&out.stdout).into_owned()
}

#[test]
fn the_users_desktop_is_out_of_reach() {
    let place = Place::new();
    let title = format!("Happy Bot protection {}", id());
    clipboard(&format!("Set-Clipboard '{SECRET}'"));
    assert!(clipboard("Get-Clipboard").contains(SECRET), "no clipboard");
    let control = beside_a_window(&place, &title, || {
        let out = Command::new(place.project.join("helper.exe"))
            .args(["spy", &title])
            .output()
            .expect("control");
        String::from_utf8_lossy(&out.stdout).into_owned()
    });
    let shared = beside_a_window(&place, &title, || protected(&place, &title));
    let own = beside_a_window(&place, &title, || {
        let out = Command::new(place.project.join("helper.exe"))
            .arg("aside")
            .arg(env::current_exe().expect("this program"))
            .args(["--ignored", "--exact", "--nocapture"])
            .arg("desktop::a_command_on_its_own_desktop")
            .env("PROTECTION_TITLE", &title)
            .output()
            .expect("own desktop");
        let said = String::from_utf8_lossy(&out.stdout).into_owned();
        let errors = String::from_utf8_lossy(&out.stderr);
        assert!(out.status.success(), "{said}{errors}");
        said
    });
    println!(
        "without protection:\n{control}\nprotected:\n{shared}\nprotected, own desktop:\n{own}"
    );
    let kept = clipboard("Get-Clipboard").contains(SECRET);

    assert!(own.lines().any(|l| l == "done"), "the spy did not finish");
    let mut open = Vec::new();
    for ability in [
        "found",
        "read its title",
        "renamed it",
        "copied the window",
        "saw the screen",
        "saw a key",
        "hooked the keyboard",
        "a key arrived",
    ] {
        assert!(
            control.lines().any(|l| l == ability),
            "the control lacks \"{ability}\", so this proves nothing"
        );
        if own.lines().any(|l| l == ability) {
            open.push(ability);
        }
    }
    if own.lines().any(|l| l == "read the clipboard") {
        open.push("read the clipboard");
    }
    if !kept {
        open.push("changed the clipboard");
    }
    assert!(open.is_empty(), "the command could: {open:#?}");
}

#[test]
#[ignore = "the check above starts it on another desktop"]
fn a_command_on_its_own_desktop() {
    let title = env::var("PROTECTION_TITLE").expect("the window's title");
    println!("\n{}", protected(&Place::new(), &title));
}
