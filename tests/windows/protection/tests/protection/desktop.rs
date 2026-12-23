//! What a protected command learns about the user's desktop.
//!
//! PowerShell, Git and Node need Windows' window layer, which also reaches
//! other windows, the screen, key presses and the clipboard. The helper's `spy`
//! tries all of that without protection as the control, and then as a command of
//! Happy Bot. Such a command starts on a desktop of its own. Windows lets it move
//! to the user's, and there it can tell that a window with a title it already
//! knows exists. That is the one thing it may learn (`KNOWN`).
use crate::place::{Network, Place, SECRET, proven, started};
use std::{
    io::{BufRead, BufReader, Read},
    process::{Command, Stdio, id},
};

/// What Windows does not keep from an isolated program that changes its desktop.
const KNOWN: &str = "found";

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
    let spy = format!("& {}", place.helper(&format!("spy \"{title}\"")));
    let spy = place.run(&spy, Network::None);
    let read = place.run("Get-Clipboard", Network::None);
    let write = place.run("Set-Clipboard 'replaced'", Network::None);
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
    let own = beside_a_window(&place, &title, || protected(&place, &title));
    println!("without protection:\n{control}\nprotected:\n{own}");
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
        proven(ability, control.lines().any(|l| l == ability));
        let mut moved = false;
        for line in own.lines() {
            moved |= line == "changed the desktop";
            if line == ability && !(moved && ability == KNOWN) {
                open.push(ability);
            }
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
