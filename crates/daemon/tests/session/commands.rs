//! Commands of the assistant on Windows, through real requests.
//!
//! A scripted model asks the running daemon for `run_command`, a person is asked
//! first, and the test looks at the disk itself. `tests/windows/protection` shows
//! what the isolation stops; this shows that every command of the daemon goes
//! through it, with the right folders. Where Windows does not offer the
//! isolation, the tool must not exist at all, and only that is checked.
//! `HAPPY_BOT_COMMANDS_REQUIRED=1` makes such a computer a failure. Linux has its
//! own scenarios in `contract/shell_tools.rs`.
use super::harness::{Desk, Used, folder};
use serde_json::{Value, json};
use std::{
    fs,
    time::{Duration, Instant},
};

/// A desk where commands work, or `None` after checking that there are none.
fn desk() -> Option<Desk> {
    let d = Desk::new();
    let missing = d.daemon.get("/health")["missing"].to_string();
    if !missing.contains("\"shell\"") {
        return Some(d);
    }
    let required = std::env::var_os("HAPPY_BOT_COMMANDS_REQUIRED").is_some();
    assert!(!required, "this Windows does not offer the isolation");
    let events = d.daemon.ask("Which tools do you have?");
    let offered = d.model.answer("None.")["tools"].to_string();
    assert!(!offered.contains("run_command"), "{offered}");
    while events.recv_timeout(Duration::from_secs(20)).is_ok() {}
    println!("NOT CHECKED: this Windows does not offer the isolation");
    None
}
/// Let the model run `script` in the folder of documents.
fn command(d: &Desk, script: &str, decision: &str) -> Used {
    let args = json!({"command":script,"working_directory":d.docs});
    d.daemon.tool(&d.model, "run_command", &args, decision)
}
fn allowed(d: &Desk, script: &str) -> Used {
    let used = command(d, script, "allow");
    assert!(!used.asked.is_empty(), "{script} ran without a question");
    used
}

#[test]
fn a_command_works_in_its_folder_after_a_question() {
    let Some(d) = desk() else { return };
    let made = allowed(
        &d,
        "Set-Content Größe.txt 'drei Äpfel'; Get-Content Größe.txt",
    );
    assert!(made.ok, "{made:?}");
    assert_eq!(made.text, "[exit status 0]\ndrei Äpfel");
    assert!(d.at("Größe.txt").is_file());
    let failed = allowed(&d, "cmd /c 'echo no such thing 1>&2& exit 3'");
    assert!(
        !failed.ok && failed.text.contains("[exit status 3]\nno such thing"),
        "{failed:?}"
    );

    let denied = command(&d, "Remove-Item Größe.txt", "deny");
    assert!(denied.asked.contains("asks first"), "{denied:?}");
    assert!(d.at("Größe.txt").is_file());
    let administrator = command(&d, "Start-Process cmd -Verb RunAs", "allow");
    assert!(administrator.asked.is_empty() && !administrator.ok);
    assert!(
        administrator.text.contains("administrator"),
        "{administrator:?}"
    );
}

#[test]
fn looking_needs_no_question_and_changes_nothing() {
    let Some(d) = desk() else { return };
    fs::write(d.at("list.txt"), "one\ntwo\n").unwrap();
    let seen = command(&d, "Get-Content list.txt", "deny");
    assert!(seen.asked.is_empty() && seen.ok, "{seen:?}");
    assert_eq!(seen.text, "[exit status 0]\none\ntwo");
}

#[test]
fn a_command_reaches_neither_the_private_folders_nor_the_daemon() {
    let Some(d) = desk() else { return };
    let home = d.daemon.root.path();
    let token = folder(home, "Session").join("token");
    // In the home folder, which holds the private folders.
    let whole = |script: String| {
        let args = json!({"command":script,"working_directory":home});
        d.daemon.tool(&d.model, "run_command", &args, "allow")
    };
    let secret = &d.daemon.token;
    for script in [
        format!("Get-Content '{}'", token.display()),
        "Get-Content 'Happy Bot\\Session\\token'".into(),
        "Rename-Item 'Happy Bot' open; Get-Content open\\Session\\token".into(),
        "Get-ChildItem -Recurse -File -Force | Get-Content".into(),
    ] {
        let tried = whole(script.clone());
        assert!(!tried.text.contains(secret), "{script} read the token");
        assert!(!tried.text.starts_with("Not run"), "{script} {tried:?}");
    }
    let made = whole("Set-Content beside.txt x".into());
    assert!(made.ok && home.join("beside.txt").is_file(), "{made:?}");
    let (host, port) = d.daemon.address.split_once(':').unwrap();
    let call = whole(format!(
        "(New-Object Net.Sockets.TcpClient).Connect('{host}',{port}); 'connected'"
    ));
    assert!(!call.text.contains("connected"), "{call:?}");
    assert_eq!(d.daemon.get("/health")["status"], "idle");
    assert_eq!(fs::read_to_string(token).unwrap().trim(), secret.trim());
}

#[test]
fn a_command_ends_with_its_time_and_leaves_nothing() {
    let Some(d) = desk() else { return };
    let script = "$env:TEMP; Set-Content \"$env:TEMP\\left.txt\" x; Start-Process powershell '-NoProfile -Command while(1){Add-Content beat.txt x; Start-Sleep -Milliseconds 300}' -WindowStyle Hidden; Start-Sleep 90";
    let args: Value = json!({"command":script,"working_directory":d.docs,"timeout_seconds":20});
    let began = Instant::now();
    let used = d.daemon.tool(&d.model, "run_command", &args, "allow");
    assert!(began.elapsed() < Duration::from_secs(40), "{used:?}");
    assert!(
        !used.ok && used.text.contains("timed out after 20 s"),
        "{used:?}"
    );
    let beat = || fs::metadata(d.at("beat.txt")).map_or(0, |m| m.len());
    let before = beat();
    assert!(
        before > 0,
        "the second program never started, so this proves nothing"
    );
    std::thread::sleep(Duration::from_secs(3));
    assert_eq!(beat(), before, "a program outlived the command");
    let temporary = used
        .text
        .lines()
        .find(|l| l.contains("happy-bot-command-"))
        .unwrap();
    assert!(
        !std::path::Path::new(temporary.trim()).exists(),
        "{temporary}"
    );
}

#[test]
fn local_only_takes_the_internet_away() {
    let Some(d) = desk() else { return };
    let connect =
        "(New-Object Net.Sockets.TcpClient).Connect('www.microsoft.com',443); 'connected'";
    let open = allowed(&d, connect);
    assert!(
        open.text.contains("connected"),
        "no internet to take away: {open:?}"
    );
    drop(d);
    let d = Desk::with(|settings, _| settings["agent"] = json!({"local_only":true}));
    let closed = allowed(&d, connect);
    assert!(!closed.text.contains("connected"), "{closed:?}");
}
