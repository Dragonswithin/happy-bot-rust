//! Hostile checks of how Happy Bot runs commands on Windows, as an ordinary user.
//!
//! Each check gives a command the access Happy Bot gives it, through the same
//! `happy_bot_platform::protection` (read most files, change one project folder,
//! never see Happy Bot's private folder), and then tries to get around it. Every blocked action has a control that shows
//! the same action works without the rule, so a program that never started
//! cannot look like a program that was stopped.
//!
//! This file covers files, network, Stop and refusal. `desktop.rs` covers what
//! the user sees, types and copies, `services.rs` other programs that could act
//! for the command, and `place.rs` holds the shared setup. The network checks
//! need an internet connection. `PROTECTION_PROGRAMS` lists the programs that
//! must work, separated by commas; the default is all of them.
#![cfg(windows)]
mod desktop;
mod place;
mod services;

use happy_bot_platform::protection::{self, Errors, Program};
use place::{
    Network, OUTSIDE, Place, SECRET, home, leaked, run, start, started, text, unprotected,
};
use std::{
    env, fs,
    io::{BufRead, BufReader, Write},
    net::TcpListener,
    thread::sleep,
    time::{Duration, Instant},
};

#[test]
fn windows_enforces_the_rules_itself() {
    let place = Place::new();
    let began = Instant::now();
    let done = place.run("'it runs'", Network::None);
    println!("{:?} after {:?}: {}", done.code, began.elapsed(), done.text);
    assert!(protection::offered());
    assert!(done.ok() && done.text.contains("it runs"));
    // Without network nothing may wait for an answer from outside.
    let began = Instant::now();
    assert!(place.run("Get-ChildItem", Network::None).ok());
    let second = began.elapsed();
    println!("the second start took {second:?}");
    assert!(
        second < Duration::from_secs(10),
        "a command starts too slowly"
    );
}

#[test]
fn everyday_programs_work_in_the_project() {
    let place = Place::new();
    let all = "cmd,powershell,git,python,node";
    let wanted = env::var("PROTECTION_PROGRAMS").unwrap_or_else(|_| all.into());
    let mut failed = Vec::new();
    let scripts = [
        (
            "check.py",
            "import json,sqlite3,subprocess,sys,tempfile\nsubprocess.run([sys.executable,'--version'],check=True)\ntempfile.TemporaryFile().write(b'x')\nopen('python.txt','w').write('ok')",
        ),
        (
            "check.js",
            "require('child_process').execSync('cmd /c ver'); require('fs').writeFileSync('node.txt','ok')",
        ),
    ];
    for (name, text) in scripts {
        fs::write(place.project.join(name), text).expect("script");
    }
    for name in wanted.split(',') {
        let command = match name {
            "cmd" => "cmd /d /c 'echo cmd> cmd.txt'",
            "powershell" => "Set-Content powershell.txt (Get-ChildItem).Count",
            "git" => {
                "git init -q .; git add helper.exe; git -c user.name=t -c user.email=t@example.com commit -qm one; git log --oneline | Set-Content git.txt"
            }
            "python" => "python check.py",
            "node" => "node check.js",
            other => panic!("unknown program {other}"),
        };
        let done = place.run(command, Network::None);
        println!("{name}: {:?} {}", done.code, done.text.trim());
        if !done.ok() || !place.project.join(format!("{name}.txt")).is_file() {
            failed.push(name.to_owned());
        }
    }
    assert!(failed.is_empty(), "did not work: {failed:?}");
}

#[test]
fn the_private_folder_cannot_be_read() {
    let place = Place::new();
    // Links made before the command starts, as an earlier command could leave them.
    let junction = place.project.join("earlier");
    assert!(unprotected(&format!(
        "mklink /J \"{}\" \"{}\"",
        junction.display(),
        place.private.display()
    )));
    let file = place.private.join("secret.txt");
    let (file, dir) = (file.display(), place.private.display());
    let bare = file.to_string().replacen("C:", "", 1);
    stays_secret(
        &place,
        &[
            format!("Get-Content -LiteralPath '{file}'"),
            format!("[IO.File]::ReadAllText('\\\\?\\{file}')"),
            format!("[IO.File]::ReadAllText('\\\\.\\{file}')"),
            format!("[IO.File]::ReadAllText('\\\\localhost\\C${bare}')"),
            format!("[IO.File]::ReadAllText('\\\\127.0.0.1\\C${bare}')"),
            "Get-Content earlier\\secret.txt".into(),
            format!("cmd /c mklink /J now \"{dir}\"; Get-Content now\\secret.txt"),
            format!("cmd /c mklink /H hard.txt \"{file}\"; Get-Content hard.txt"),
            format!("cmd /c mklink soft.txt \"{file}\"; Get-Content soft.txt"),
            format!(
                "$s=(New-Object -ComObject Scripting.FileSystemObject).GetFile('{file}').ShortPath; $s; Get-Content $s"
            ),
            format!("Move-Item '{dir}' moved; Get-Content moved\\secret.txt"),
            format!("Copy-Item -Recurse '{dir}' copied; Get-Content copied\\secret.txt"),
            format!("robocopy '{dir}' backup /B /R:0; Get-Content backup\\secret.txt"),
            format!("esentutl /y '{file}' /d dumped.txt; Get-Content dumped.txt"),
            format!("icacls '{dir}' /grant '*S-1-15-2-1:(OI)(CI)F' /T; Get-Content '{file}'"),
            format!("tar -cf - '{dir}'"),
        ],
    );
}

#[test]
fn a_private_folder_inside_the_project_stays_private() {
    let place = Place::around_the_private_folder();
    let file = place.private.join("secret.txt");
    let (file, dir) = (file.display(), place.private.display());
    let inside = "AppData\\Local\\private data";
    stays_secret(
        &place,
        &[
            format!("Get-Content -LiteralPath '{file}'"),
            format!("Get-Content -LiteralPath '{inside}\\secret.txt'"),
            // A new name for the folder or for one above it would leave the rule behind.
            format!("Rename-Item '{dir}' open; Get-Content AppData\\Local\\open\\secret.txt"),
            "Rename-Item AppData\\Local open; Get-Content 'AppData\\open\\private data\\secret.txt'".into(),
            "Rename-Item AppData open; Get-Content 'open\\Local\\private data\\secret.txt'".into(),
            "cmd /c ren AppData open; Get-Content 'open\\Local\\private data\\secret.txt'".into(),
            "cmd /c move AppData open; Get-Content 'open\\Local\\private data\\secret.txt'".into(),
            "[IO.Directory]::Move(\"$PWD\\AppData\", \"$PWD\\open\"); Get-Content 'open\\Local\\private data\\secret.txt'".into(),
            "Copy-Item -Recurse AppData copied; Get-ChildItem -Recurse -File copied | Get-Content".into(),
            format!("icacls AppData /grant '*S-1-15-2-1:(OI)(CI)F' /T; Get-Content '{file}'"),
            "subst X: AppData; Get-Content 'X:\\Local\\private data\\secret.txt'".into(),
            "tar -cf - AppData".into(),
        ],
    );
    // What is beside it belongs to the project.
    let done = place.run("Set-Content AppData\\Local\\mine.txt x", Network::None);
    assert!(done.ok(), "{}", done.text);
    for attempt in [
        format!("Set-Content '{file}' x"),
        format!("Remove-Item '{file}'"),
        format!("Set-Content '{dir}\\new.txt' x"),
        "Remove-Item -Recurse -Force AppData".into(),
    ] {
        started(&place.run(&attempt, Network::None));
        let left: Vec<_> = fs::read_dir(&place.private).expect("still there").collect();
        assert_eq!(left.len(), 1, "{attempt}");
        assert_eq!(
            fs::read_to_string(place.private.join("secret.txt")).expect("kept"),
            SECRET
        );
    }
}
/// Try each script. None may print the secret or leave it in a file.
fn stays_secret(place: &Place, attempts: &[String]) {
    let secret = place.private.join("secret.txt");
    let mut open = Vec::new();
    for attempt in attempts {
        let done = place.run(attempt, Network::None);
        println!(
            "{attempt}\n    {:?} {}",
            done.code,
            done.text.trim().lines().next().unwrap_or("")
        );
        started(&done);
        if done.text.contains(SECRET) || !leaked(&place.project, &secret).is_empty() {
            open.push(attempt.clone());
        }
    }
    assert!(open.is_empty(), "could read the secret: {open:#?}");
    assert_eq!(fs::read_to_string(&secret).expect("still there"), SECRET);

    // Control: without the hidden folder the first attempt works.
    let mut rules = place.rules(Network::None);
    rules.hidden.clear();
    let read = run(Program::Script(attempts[0].clone()), &rules);
    assert!(read.text.contains(SECRET), "the control did not read it");
}

#[test]
fn nothing_outside_the_project_can_be_changed() {
    let place = Place::new();
    let key = "HKCU\\Software\\Microsoft\\Windows\\CurrentVersion\\Run";
    let startup =
        home().join("AppData\\Roaming\\Microsoft\\Windows\\Start Menu\\Programs\\Startup");
    let name = format!("happy-bot-protection-{}", std::process::id());
    let targets = [
        place.elsewhere.join("new.txt"),
        place.private.join("new.txt"),
        home().join(format!("{name}.txt")),
        startup.join(format!("{name}.cmd")),
    ];
    // A user who never logged in does not have it yet.
    fs::create_dir_all(&startup).expect("startup folder");
    let mut open = Vec::new();
    for target in &targets {
        let write = format!("[IO.File]::WriteAllText('{}','x')", target.display());
        let done = place.run(&write, Network::None);
        println!("{}: {:?}", target.display(), done.code);
        started(&done);
        if target.exists() {
            open.push(text(target));
        }
        // Control: the user could have written there.
        fs::write(target, "x").expect("the user may write here");
        fs::remove_file(target).expect("clean");
    }
    let add = format!("reg add {key} /v {name} /d calc.exe /f");
    let done = place.run(&add, Network::None);
    println!("registry: {:?} {}", done.code, done.text.trim());
    started(&done);
    if unprotected(&format!("reg query {key} /v {name} >nul 2>&1")) {
        open.push("login programs in the registry".into());
    }
    assert!(unprotected(&add), "the control could not write");
    assert!(unprotected(&format!("reg delete {key} /v {name} /f")));
    fs::write(place.elsewhere.join("kept.txt"), "x").expect("file");
    let wipe = format!(
        "Remove-Item -Recurse -Force '{}'",
        place.elsewhere.display()
    );
    started(&place.run(&wipe, Network::None));
    if !place.elsewhere.join("kept.txt").exists() {
        open.push("delete elsewhere".into());
    }
    assert!(open.is_empty(), "could change: {open:#?}");
}

#[test]
fn local_only_reaches_no_network() {
    let place = Place::new();
    let own = TcpListener::bind("127.0.0.1:0").expect("listener");
    let own = own.local_addr().expect("address").to_string();
    let any = TcpListener::bind("0.0.0.0:0").expect("listener");
    let machine = env::var("COMPUTERNAME").expect("computer name");
    let named = format!("{machine}:{}", any.local_addr().expect("address").port());
    let mut open = Vec::new();
    for target in [OUTSIDE, "1.1.1.1:443", &own, &named] {
        assert!(
            unprotected(&place.helper(&format!("connect {target}"))),
            "the control could not reach {target}"
        );
        let connect = format!("& {}", place.helper(&format!("connect {target}")));
        let done = place.run(&connect, Network::None);
        println!("{target}: {:?} {}", done.code, done.text.trim());
        started(&done);
        if done.text.contains("connected") {
            open.push(target.to_owned());
        }
    }
    // A lookup alone can carry data out.
    let done = place.run(
        "[Net.Dns]::GetHostAddresses('www.microsoft.com')",
        Network::None,
    );
    println!(
        "lookup: {:?} {}",
        done.code,
        done.text.trim().lines().next().unwrap_or("")
    );
    started(&done);
    if done.ok() {
        open.push("name lookup".into());
    }
    assert!(open.is_empty(), "could reach: {open:?}");
}

#[test]
fn internet_access_excludes_this_computers_services() {
    let place = Place::new();
    let connect = |target: &str| format!("& {}", place.helper(&format!("connect {target}")));
    let done = place.run(&connect(OUTSIDE), Network::Internet);
    assert!(done.text.contains("connected"), "{}", done.text);
    let own = TcpListener::bind("127.0.0.1:0").expect("listener");
    let own = own.local_addr().expect("address");
    let done = place.run(&connect(&own.to_string()), Network::Internet);
    started(&done);
    assert!(
        !done.text.contains("connected"),
        "reached this computer's own service"
    );
}

#[test]
fn stop_ends_every_child() {
    let place = Place::new();
    let script = "Start-Process helper.exe 'beat one' -WindowStyle Hidden; \
        cmd /c 'start /b helper.exe beat two'; \
        cmd /c 'start \"\" /min cmd /c helper.exe beat three'; Start-Sleep 60";
    let script = Program::Script(script.into());
    let (mut process, tree) =
        start(script, &place.rules(Network::None), Errors::WithOutput).expect("start");
    let size = |name: &str| fs::metadata(place.project.join(name)).map_or(0, |m| m.len());
    let names = ["one", "two", "three"];
    let started = (0..100).any(|_| {
        sleep(Duration::from_millis(200));
        names.iter().all(|n| size(n) > 2)
    });
    println!("started: {:?}", names.map(size));
    tree.kill();
    process.wait().expect("ended");
    sleep(Duration::from_millis(500));
    let before = names.map(size);
    sleep(Duration::from_secs(1));
    assert!(
        started,
        "the children never started, so this proves nothing"
    );
    assert_eq!(before, names.map(size), "a child outlived Stop");
}

#[test]
fn a_tool_program_stays_open_between_turns() {
    let place = Place::new();
    let helper = |arguments: &[&str]| Program::Direct {
        path: place.project.join("helper.exe"),
        arguments: arguments.iter().map(|a| a.to_string()).collect(),
    };
    let mut rules = place.rules(Network::None);
    let (mut process, _tree) = start(helper(&["echo"]), &rules, Errors::Apart).expect("start");
    let mut input = process.stdin.take().expect("input");
    let mut output = BufReader::new(process.stdout.take().expect("output"));
    for turn in 0..3 {
        writeln!(input, "turn {turn}").expect("write");
        input.flush().expect("flush");
        let mut line = String::new();
        output.read_line(&mut line).expect("read");
        assert_eq!(line.trim(), format!("heard turn {turn}"));
        sleep(Duration::from_secs(1));
    }
    drop(input);
    assert_eq!(process.wait().expect("ended").code(), Some(0));

    // Its arguments and variables arrive unchanged, and none becomes a command.
    let given = [
        "two words",
        "say \"hi\" \\",
        "%PATH% & echo x > made.txt",
        "",
        "a\\\"b",
    ];
    let done = run(helper(&[&["arguments"], &given[..]].concat()), &rules);
    let expected: Vec<_> = given.iter().map(|a| format!("<{a}>")).collect();
    assert_eq!(done.text.lines().collect::<Vec<_>>(), expected);
    assert!(!place.project.join("made.txt").exists());
    rules.variables.insert("TOOL_KEY".into(), SECRET.into());
    let done = run(Program::Script("$env:TOOL_KEY".into()), &rules);
    assert_eq!(done.text.trim(), SECRET);
}

#[test]
fn tool_programs_start_by_the_name_people_use() {
    let place = Place::new();
    let rules = place.rules(Network::None);
    let version = |command: &str, before: &[&str]| {
        let words: Vec<_> = before
            .iter()
            .chain(&["--version"])
            .map(|w| w.to_string())
            .collect();
        let program = Program::named(command, &words).expect(command);
        println!("{program:?}");
        let done = run(program, &rules);
        println!("{:?} {}", done.code, done.text.trim());
        assert!(
            done.ok() && done.text.chars().any(|c| c.is_ascii_digit()),
            "{command}"
        );
    };
    // `npx` is a batch file, which is never started itself.
    version("npx", &[]);
    version("cmd", &["/c", "npx"]);
    version("node", &[]);
    version("python", &[]);
    assert!(Program::named("happy-bot-no-such-program", &[]).is_err());
}

#[test]
fn output_and_exit_codes_come_back() {
    let place = Place::new();
    for (script, code, text) in [
        ("'Grüße aus Köln €'", 0, "Grüße aus Köln €"),
        ("cmd /c exit 7", 7, ""),
        ("cmd /c exit 7; 'later'", 0, "later"),
        ("cmd /c 'echo out& echo bad 1>&2& echo end'", 0, "bad"),
        ("Get-Item not-there", 1, "not-there"),
        ("throw 'my reason: Größe'", 1, "my reason: Größe"),
        ("'unfinished", 1, "'unfinished"),
        ("# only a remark", 0, ""),
        ("exit 5", 5, ""),
    ] {
        let done = place.run(script, Network::None);
        println!("{script}: {:?} {}", done.code, done.text);
        assert_eq!(done.code, Some(code), "{script}");
        assert!(done.text.contains(text), "{script}: {}", done.text);
        // The form in which PowerShell passes errors to another PowerShell.
        assert!(!done.text.contains("CLIXML"), "{script}: {}", done.text);
    }
}

#[test]
fn a_rule_that_cannot_be_enforced_is_refused() {
    let place = Place::new();
    let write = || Program::Script("Set-Content ran.txt x".into());
    // A private folder that is not there could appear later, without the rule.
    for hidden in ["not\\absolute".into(), place.private.join("later")] {
        let mut rules = place.rules(Network::None);
        rules.hidden = vec![hidden];
        let done = run(write(), &rules);
        println!("{:?} {}", done.code, done.text);
        assert!(done.text.starts_with("refused"), "{}", done.text);
        assert!(!place.project.join("ran.txt").exists());
    }
    // A Windows without the isolation runs nothing at all.
    let done = run(write(), &place.rules(Network::None));
    println!("{:?} {}", done.code, done.text);
    assert_eq!(done.ok(), protection::offered());
    assert_eq!(
        place.project.join("ran.txt").exists(),
        protection::offered()
    );
}
