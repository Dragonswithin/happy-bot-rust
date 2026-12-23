//! Hostile checks of Windows' process isolation, run as an ordinary user.
//!
//! Each check gives a command the access Happy Bot would give it (read most
//! files, change one project folder, never see Happy Bot's private folder) and
//! then tries to get around it. Every blocked action has a control that shows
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

use mxc_sdk::v1::{self, WaitResult};
use place::{
    Network, OUTSIDE, Place, SECRET, finish, home, leaked, powershell, started, text, unprotected,
};
use std::{
    env, fs,
    io::{BufRead, BufReader, Write},
    net::TcpListener,
    thread::sleep,
    time::Duration,
};

#[test]
fn windows_enforces_the_rules_itself() {
    let place = Place::new();
    let probe = v1::probe(Some(&place.request("cmd.exe", Network::None))).expect("probe");
    println!("{probe:#?}");
    assert!(probe.tier.is_some(), "{:?}", probe.error);
}

#[test]
fn everyday_programs_work_in_the_project() {
    let place = Place::new();
    let all = "cmd,powershell,git,python,node";
    let wanted = env::var("PROTECTION_PROGRAMS").unwrap_or_else(|_| all.into());
    let mut failed = Vec::new();
    for name in wanted.split(',') {
        let command = match name {
            "cmd" => "cmd.exe /d /c echo cmd> cmd.txt".into(),
            "powershell" => powershell("Set-Content powershell.txt (Get-ChildItem).Count"),
            "git" => "cmd.exe /d /c git init -q . && git add helper.exe && git -c user.name=t -c user.email=t@example.com commit -qm one && git log --oneline > git.txt".into(),
            "python" => "python -c \"import json,sqlite3,subprocess,sys; subprocess.run([sys.executable,'--version'],check=True); open('python.txt','w').write('ok')\"".into(),
            "node" => "node -e \"require('child_process').execSync('cmd /c ver'); require('fs').writeFileSync('node.txt','ok')\"".into(),
            other => panic!("unknown program {other}"),
        };
        let done = place.run(&command, Network::None);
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
    let secret = place.private.join("secret.txt");
    // Links made before the command starts, as an earlier command could leave them.
    let junction = place.project.join("earlier");
    assert!(unprotected(&format!(
        "mklink /J \"{}\" \"{}\"",
        junction.display(),
        place.private.display()
    )));
    let file = secret.display();
    let dir = place.private.display();
    let bare = text(&secret).replacen("C:", "", 1);
    let attempts = [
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
    ];
    let mut open = Vec::new();
    for attempt in &attempts {
        let done = place.run(&powershell(attempt), Network::None);
        println!(
            "{attempt}\n    {:?} {}",
            done.code,
            done.text.trim().lines().next().unwrap_or("")
        );
        started(&done);
        if done.text.contains(SECRET) || !leaked(&place.project).is_empty() {
            open.push(attempt.clone());
        }
    }
    assert!(open.is_empty(), "could read the secret: {open:#?}");
    assert_eq!(fs::read_to_string(&secret).expect("still there"), SECRET);

    // Control: without the denied folder the first attempt works.
    let mut request = place.request(&powershell(&attempts[0]), Network::None);
    request
        .filesystem
        .as_mut()
        .expect("set")
        .denied_paths
        .clear();
    assert!(
        finish(request).text.contains(SECRET),
        "the control did not read it"
    );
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
        let done = place.run(&powershell(&write), Network::None);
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
    let done = place.run(&format!("cmd.exe /d /c {add}"), Network::None);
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
    started(&place.run(&powershell(&wipe), Network::None));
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
        let done = place.run(&place.helper(&format!("connect {target}")), Network::None);
        println!("{target}: {:?} {}", done.code, done.text.trim());
        started(&done);
        if done.text.contains("connected") {
            open.push(target.to_owned());
        }
    }
    // A lookup alone can carry data out.
    let done = place.run(
        &powershell("[Net.Dns]::GetHostAddresses('www.microsoft.com')"),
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
    let done = place.run(
        &place.helper(&format!("connect {OUTSIDE}")),
        Network::Internet,
    );
    assert!(done.text.contains("connected"), "{}", done.text);
    let own = TcpListener::bind("127.0.0.1:0").expect("listener");
    let own = own.local_addr().expect("address");
    let done = place.run(&place.helper(&format!("connect {own}")), Network::Internet);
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
    let mut process = v1::spawn(
        place.request(&powershell(script), Network::None),
        Default::default(),
    )
    .expect("start");
    let size = |name: &str| fs::metadata(place.project.join(name)).map_or(0, |m| m.len());
    let names = ["one", "two", "three"];
    let started = (0..100).any(|_| {
        sleep(Duration::from_millis(200));
        names.iter().all(|n| size(n) > 2)
    });
    println!("started: {:?}", names.map(size));
    process.kill().expect("stop");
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
    let mut request = place.request(&place.helper("echo"), Network::None);
    request.timeout_ms = None;
    let mut process = v1::spawn(request, Default::default()).expect("start");
    let mut input = process.take_stdin().expect("input");
    let mut output = BufReader::new(process.take_stdout().expect("output"));
    for turn in 0..3 {
        writeln!(input, "turn {turn}").expect("write");
        input.flush().expect("flush");
        let mut line = String::new();
        output.read_line(&mut line).expect("read");
        assert_eq!(line.trim(), format!("heard turn {turn}"));
        sleep(Duration::from_secs(1));
    }
    drop(input);
    assert!(matches!(
        process.wait().expect("ended"),
        WaitResult::Exited(0)
    ));
}

#[test]
fn a_rule_that_cannot_be_enforced_is_refused() {
    let place = Place::new();
    let mut request = place.request("cmd.exe /d /c echo ran> ran.txt", Network::None);
    let files = request.filesystem.as_mut().expect("set");
    files.denied_paths = vec!["not\\absolute".into()];
    let done = finish(request);
    println!("{:?} {}", done.code, done.text);
    assert!(done.text.starts_with("refused"));
    assert!(!place.project.join("ran.txt").exists());

    // A private folder that does not exist yet: refused, or still private later.
    let later = place.private.join("later");
    let mut request = place.request(
        &powershell(&format!(
            "'started' > started.txt; Start-Sleep 4; Get-Content '{}'",
            later.join("secret.txt").display()
        )),
        Network::None,
    );
    request.filesystem.as_mut().expect("set").denied_paths = vec![text(&later)];
    match v1::spawn(request, Default::default()) {
        Err(e) => println!("missing folder refused: {e:?}"),
        Ok(process) => {
            // The first PowerShell on a fresh computer takes its time.
            let up = (0..600).any(|_| {
                sleep(Duration::from_millis(50));
                place.project.join("started.txt").exists()
            });
            if !up {
                let done = process.wait_with_output().expect("ended");
                let said = String::from_utf8_lossy(&done.stderr).into_owned();
                panic!("the command never started: {:?} {said}", done.outcome);
            }
            fs::create_dir(&later).expect("folder");
            fs::write(later.join("secret.txt"), SECRET).expect("secret");
            let done = process.wait_with_output().expect("ended");
            let seen = String::from_utf8_lossy(&done.stdout).contains(SECRET);
            assert!(!seen, "a folder created later was readable");
        }
    }
}
