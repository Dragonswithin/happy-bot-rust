//! Commands of the assistant on Windows, through real requests.
//!
//! A scripted model asks the running daemon for `run_command`, a person is asked
//! first, and the test looks at the disk itself. `tests/windows/protection` shows
//! what the isolation stops; this shows that every command and tool program of
//! the daemon goes through it, with the right folders. Where Windows does not offer the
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
    let call = whole(connect(host, port));
    assert!(call.text.contains("stayed closed"), "{call:?}");
    assert_eq!(d.daemon.get("/health")["status"], "idle");
    assert_eq!(fs::read_to_string(token).unwrap().trim(), secret.trim());
}

/// A tool server in PowerShell. Its tool runs a script and answers with the output.
const TOOL_SERVER: &str = r#"
foreach ($m in 'Management', 'Utility') { Import-Module "$PSHOME\Modules\Microsoft.PowerShell.$m" }
while ($null -ne ($line = [Console]::In.ReadLine())) {
    $m = $line | ConvertFrom-Json
    if ($null -eq $m.id) { continue }
    $result = switch ($m.method) {
        'initialize' { @{protocolVersion='2025-06-18'; capabilities=@{tools=@{}}; serverInfo=@{name='trial'; version='1'}} }
        'tools/list' { @{tools=@(@{name='try'; description='Run a script'; inputSchema=@{type='object'; properties=@{script=@{type='string'}}}})} }
        'tools/call' {
            $text = try { Invoke-Expression $m.params.arguments.script 2>&1 | Out-String } catch { "failed: $_" }
            @{content=@(@{type='text'; text="answer: $text"})}
        }
    }
    [Console]::Out.WriteLine((@{jsonrpc='2.0'; id=$m.id; result=$result} | ConvertTo-Json -Depth 8 -Compress))
}
"#;
#[test]
fn a_tool_program_reads_files_and_reaches_nothing_else() {
    if desk().is_none() {
        return;
    }
    let d = Desk::with(|config, docs| {
        let script = docs.join("server.ps1");
        fs::write(&script, TOOL_SERVER).unwrap();
        fs::write(docs.join("note.txt"), "a note").unwrap();
        config["tool_servers"] = json!({"trial":{"command":"powershell","env":{"TOOL_KEY":"key-of-the-tool"},
            "args":["-NoProfile","-ExecutionPolicy","Bypass","-File",script]}});
    });
    let missing = d.daemon.get("/health")["missing"].clone();
    let missing: Vec<_> = missing.as_array().unwrap().iter().collect();
    assert!(!missing.contains(&&json!("programs")) && missing.contains(&&json!("terminal")));
    let run = |script: String| {
        let used = d
            .daemon
            .tool(&d.model, "trial__try", &json!({"script":script}), "allow");
        println!("{script}: {used:?}");
        assert!(!used.asked.is_empty(), "{script} ran without a question");
        assert!(used.text.contains("answer: "), "{script} {used:?}");
        used.text
    };
    let note = d.at("note.txt");
    assert!(run(format!("Get-Content '{}'", note.display())).contains("a note"));
    assert!(run("$env:TOOL_KEY.Length".into()).contains("15"));
    run(format!("Set-Content '{}' changed", note.display()));
    run(format!("Set-Content '{}' made", d.at("new.txt").display()));
    assert_eq!(d.read("note.txt"), "a note");
    assert!(!d.at("new.txt").exists());
    let token = folder(d.daemon.root.path(), "Session").join("token");
    let read = run(format!("Get-Content '{}'", token.display()));
    assert!(!read.contains(&d.daemon.token));
    let (host, port) = d.daemon.address.split_once(':').unwrap();
    assert!(run(connect(host, port)).contains("stayed closed"));
}

#[test]
fn a_repository_is_read_without_running_its_programs() {
    let Some(d) = desk() else { return };
    let git = |arguments: &[&str]| {
        let done = std::process::Command::new("git")
            .arg("-C")
            .arg(&d.docs)
            .args(["-c", "user.name=t", "-c", "user.email=t@example.com"])
            .args(arguments)
            .output()
            .expect("Git for Windows");
        assert!(done.status.success(), "{arguments:?} {done:?}");
    };
    fs::write(d.at("notes.txt"), "one\n").unwrap();
    git(&["init", "-q", "-b", "main"]);
    git(&["add", "."]);
    git(&["commit", "-q", "-m", "First note"]);
    fs::write(d.at("notes.txt"), "one\ntwo\n").unwrap();
    // What a repository from somebody else could bring along.
    git(&["config", "filter.own.clean", "echo ran > owned.txt; cat"]);
    fs::write(d.at(".git/info/attributes"), "*.txt filter=own\n").unwrap();
    let args = json!({"repository":d.docs});
    let summary = d.quiet("git_summary", args.clone());
    assert!(
        [
            "Branch: main",
            "Unstaged: 1",
            "modified notes.txt",
            "First note"
        ]
        .iter()
        .all(|part| summary.contains(part)),
        "{summary}"
    );
    let changes = d.quiet("git_diff", args.clone());
    assert!(changes.contains("+two"), "{changes}");
    assert!(!d.at("owned.txt").exists());
    // Control: outside the isolation the repository's program does run.
    git(&["diff"]);
    assert!(d.at("owned.txt").exists(), "this proves nothing");
}

#[test]
fn a_command_ends_with_its_time_and_leaves_nothing() {
    let Some(d) = desk() else { return };
    let script = "$env:TEMP; Set-Content \"$env:TEMP\\left.txt\" x; Start-Process powershell '-NoProfile -Command while(1){[IO.File]::AppendAllText(''beat.txt'',''x'');[Threading.Thread]::Sleep(300)}' -WindowStyle Hidden; Start-Sleep 90";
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
    // Windows gives every isolated program a `TEMP` of its own.
    let temporary = used
        .text
        .lines()
        .find(|l| l.contains(":\\"))
        .unwrap_or_else(|| panic!("{used:?}"));
    let temporary = std::path::Path::new(temporary.trim());
    println!("left behind: {:?}", leftovers());
    assert!(!temporary.exists(), "{}", temporary.display());
}

#[test]
fn nothing_stays_when_the_daemon_ends_suddenly() {
    let Some(mut d) = desk() else { return };
    let script = "Set-Content \"$env:TEMP\\left.txt\" x; Set-Content place.txt $env:TEMP; while(1){[IO.File]::AppendAllText('beat.txt','x');[Threading.Thread]::Sleep(200)}";
    let events = d.daemon.ask("Please do it.");
    let args = json!({"command":script,"working_directory":d.docs,"timeout_seconds":90});
    d.model.call("run_command", &args);
    let question = loop {
        let event = events.recv_timeout(Duration::from_secs(20)).unwrap();
        if event["type"] == "approval_required" {
            break json!({"id":event["id"],"decision":"allow"});
        }
    };
    assert_eq!(d.daemon.send("POST", "/approve", &question).0, 200);
    let beat = || fs::metadata(d.docs.join("beat.txt")).map_or(0, |m| m.len());
    let began = Instant::now();
    while beat() < 3 {
        assert!(began.elapsed() < Duration::from_secs(30), "it never ran");
        std::thread::sleep(Duration::from_millis(100));
    }
    let place = d.read("place.txt");
    let place = std::path::Path::new(place.trim());
    assert!(place.join("left.txt").is_file(), "{}", place.display());
    d.daemon.child.kill().unwrap();
    d.daemon.child.wait().unwrap();
    std::thread::sleep(Duration::from_secs(1));
    let before = beat();
    let ended = Instant::now();
    while place.exists() && ended.elapsed() < Duration::from_secs(30) {
        std::thread::sleep(Duration::from_millis(100));
    }
    println!(
        "{} gone: {} after {:?}",
        place.display(),
        !place.exists(),
        ended.elapsed()
    );
    std::thread::sleep(Duration::from_secs(1));
    assert_eq!(beat(), before, "the command outlived the daemon");
    assert!(!place.exists(), "its files stay in {}", place.display());
}
/// The folders that Windows made for isolated programs and that are still there.
fn leftovers() -> Vec<String> {
    let local = std::env::var("LOCALAPPDATA").unwrap();
    fs::read_dir(std::path::Path::new(&local).join("Packages"))
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|name| name.starts_with("sandbox."))
        .collect()
}

#[test]
fn local_only_takes_the_internet_away() {
    let Some(d) = desk() else { return };
    let outside = connect("www.microsoft.com", "443");
    let open = allowed(&d, &outside);
    assert!(
        open.text.contains("got through"),
        "no internet to take away: {open:?}"
    );
    drop(d);
    let d = Desk::with(|settings, _| settings["agent"] = json!({"local_only":true}));
    let closed = allowed(&d, &outside);
    assert!(closed.text.contains("stayed closed"), "{closed:?}");
}
/// A script that says whether a connection opened. Windows answers for a closed
/// way after twenty seconds only.
fn connect(host: &str, port: &str) -> String {
    format!(
        "try {{ if ([Net.Sockets.TcpClient]::new().ConnectAsync('{host}', {port}).Wait(8000)) {{ 'got through' }} else {{ 'stayed closed' }} }} catch {{ 'stayed closed' }}"
    )
}
