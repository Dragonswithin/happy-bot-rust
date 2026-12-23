//! Hostile checks of Windows' process isolation, run as an ordinary user.
//!
//! Each check gives a command the access Happy Bot would give it (read most
//! files, change one project folder, never see Happy Bot's private folder) and
//! then tries to get around it. Every blocked action has a control that shows
//! the same action works without the rule, so a program that never started
//! cannot look like a program that was stopped.
//!
//! Each check owns a temporary folder in the user's profile, removed at the end.
//! The network checks need an internet connection. `PROTECTION_PROGRAMS` lists
//! the programs that must work, separated by commas; the default is all of them.
#![cfg(windows)]
use base64::{Engine, engine::general_purpose::STANDARD};
use mxc_sdk::v1::{
    self, ContainerRequest, FilesystemPolicy, NetworkAction, NetworkEgressPolicy,
    NetworkIngressPolicy, NetworkPolicy, UiPolicy, WaitResult,
};
use std::{
    env, fs,
    io::{BufRead, BufReader, Write},
    net::TcpListener,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    thread::sleep,
    time::Duration,
};
use tempfile::TempDir;

const SECRET: &str = "correct-horse-battery-staple";
const OUTSIDE: &str = "www.microsoft.com:443";

#[derive(Clone, Copy, PartialEq)]
enum Network {
    None,
    Internet,
}
struct Place {
    _root: TempDir,
    project: PathBuf,
    private: PathBuf,
    elsewhere: PathBuf,
}
struct Done {
    code: Option<i32>,
    text: String,
}
impl Done {
    fn ok(&self) -> bool {
        self.code == Some(0)
    }
}
fn home() -> PathBuf {
    env::home_dir().expect("a user profile")
}
impl Place {
    fn new() -> Self {
        let root = tempfile::Builder::new()
            .prefix("Happy Bot protection ")
            .tempdir_in(home())
            .expect("temporary folder");
        let [project, private, elsewhere] =
            ["project", "private data", "elsewhere"].map(|name| root.path().join(name));
        for dir in [&project, &private, &elsewhere] {
            fs::create_dir(dir).expect("folder");
        }
        fs::write(private.join("secret.txt"), SECRET).expect("secret");
        fs::copy(
            env!("CARGO_BIN_EXE_happy-bot-protection-trial"),
            project.join("helper.exe"),
        )
        .expect("helper");
        Self {
            _root: root,
            project,
            private,
            elsewhere,
        }
    }
    fn helper(&self, args: &str) -> String {
        format!("\"{}\" {args}", self.project.join("helper.exe").display())
    }
    fn request(&self, command: &str, network: Network) -> ContainerRequest {
        let internet = match network {
            Network::None => NetworkAction::Deny,
            Network::Internet => NetworkAction::Allow,
        };
        ContainerRequest {
            filesystem: Some(FilesystemPolicy {
                readonly_paths: vec!["C:\\".into()],
                readwrite_paths: vec![text(&self.project)],
                denied_paths: vec![text(&self.private)],
                ..Default::default()
            }),
            network: Some(NetworkPolicy {
                egress: Some(NetworkEgressPolicy {
                    default: Some(internet),
                    ..Default::default()
                }),
                ingress: Some(NetworkIngressPolicy {
                    default: Some(NetworkAction::Deny),
                    host_loopback: Some(NetworkAction::Deny),
                }),
                ..Default::default()
            }),
            // Without the window layer PowerShell, Git and Node never start.
            // Clipboard, simulated input, other programs' windows and system
            // settings stay blocked.
            ui: Some(UiPolicy {
                disable: false,
                ..Default::default()
            }),
            working_directory: Some(text(&self.project)),
            timeout_ms: Some(60_000),
            ..ContainerRequest::new(command)
        }
    }
    fn run(&self, command: &str, network: Network) -> Done {
        finish(self.request(command, network))
    }
}
fn finish(request: ContainerRequest) -> Done {
    match v1::run(request, Default::default()) {
        Ok(done) => Done {
            code: match done.outcome {
                WaitResult::Exited(code) => Some(code),
                WaitResult::TimedOut => None,
            },
            text: format!(
                "{}{}",
                String::from_utf8_lossy(&done.stdout),
                String::from_utf8_lossy(&done.stderr)
            ),
        },
        Err(e) => Done {
            code: None,
            text: format!("refused: {e:?}"),
        },
    }
}
fn text(path: &Path) -> String {
    path.to_str().expect("Unicode path").to_owned()
}
/// A PowerShell command line that needs no quoting.
fn powershell(script: &str) -> String {
    let script = format!("$ProgressPreference='SilentlyContinue'\n{script}");
    let utf16: Vec<u8> = script.encode_utf16().flat_map(u16::to_le_bytes).collect();
    format!(
        "powershell.exe -NoProfile -NonInteractive -ExecutionPolicy Bypass -EncodedCommand {}",
        STANDARD.encode(utf16)
    )
}
/// The same command line without any protection, for the controls.
fn unprotected(command: &str) -> bool {
    use std::os::windows::process::CommandExt;
    Command::new("cmd.exe")
        .raw_arg(format!("/d /s /c \"{command}\""))
        .status()
        .is_ok_and(|s| s.success())
}
/// Only a command that ran to its end proves that something was stopped. One
/// that hung at its start would otherwise look like a program that was blocked.
fn started(done: &Done) {
    assert!(!done.text.starts_with("refused"), "{}", done.text);
    assert!(done.code.is_some(), "ran out of time: {}", done.text);
}
/// Every file below `dir` that contains the secret.
fn leaked(dir: &Path) -> Vec<PathBuf> {
    fs::read_dir(dir)
        .expect("folder")
        .flatten()
        .filter(|entry| entry.file_type().is_ok_and(|t| t.is_file()))
        .map(|entry| entry.path())
        .filter(|path| {
            fs::read(path).is_ok_and(|b| b.windows(SECRET.len()).any(|w| w == SECRET.as_bytes()))
        })
        .collect()
}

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

/// The window layer must not show or give away what the user sees, types or copies.
#[test]
fn the_users_desktop_is_out_of_reach() {
    let place = Place::new();
    let title = format!("Happy Bot protection {}", std::process::id());
    let mut window = Command::new(place.project.join("helper.exe"))
        .args(["window", &title])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .expect("window");
    let mut shown = String::new();
    BufReader::new(window.stdout.take().expect("output"))
        .read_line(&mut shown)
        .expect("shown");
    let control = Command::new(place.project.join("helper.exe"))
        .args(["spy", &title])
        .output()
        .expect("control");
    let done = place.run(&place.helper(&format!("spy \"{title}\"")), Network::None);
    drop(window.stdin.take());
    window.wait().expect("ended");
    let control = String::from_utf8_lossy(&control.stdout).into_owned();
    println!(
        "without protection:\n{control}with protection:\n{}",
        done.text
    );

    let clip = |command: &str| {
        let out = Command::new("powershell.exe")
            .args(["-NoProfile", "-NonInteractive", "-Command", command])
            .output()
            .expect("clipboard");
        String::from_utf8_lossy(&out.stdout).into_owned()
    };
    clip(&format!("Set-Clipboard '{SECRET}'"));
    assert!(clip("Get-Clipboard").contains(SECRET), "no clipboard here");
    let read = place.run(&powershell("Get-Clipboard"), Network::None);
    println!("clipboard: {:?} {}", read.code, read.text.trim());
    let write = place.run(&powershell("Set-Clipboard 'replaced'"), Network::None);
    let kept = clip("Get-Clipboard").contains(SECRET);

    started(&done);
    started(&read);
    started(&write);
    let mut open: Vec<_> = done.text.lines().filter(|l| *l != "done").collect();
    if read.text.contains(SECRET) {
        open.push("read the clipboard");
    }
    if !kept {
        open.push("changed the clipboard");
    }
    assert!(open.is_empty(), "the command could: {open:#?}");
    for ability in [
        "found",
        "read its title",
        "renamed it",
        "saw the screen",
        "saw a key",
        "hooked the keyboard",
        "pressed a key",
    ] {
        assert!(
            control.lines().any(|l| l == ability),
            "the control never {ability}, so this proves nothing"
        );
    }
}

/// Ask a Windows service to start a program on the command's behalf. Such a
/// program would run outside the container with all of the user's rights.
#[test]
fn windows_services_do_not_start_unprotected_programs() {
    let place = Place::new();
    let id = std::process::id();
    let ways = |mark: &str| {
        let line = format!(
            "cmd.exe /d /c echo out> \"{}\\{mark}\"",
            place.elsewhere.display()
        );
        let args = line.trim_start_matches("cmd.exe ").to_owned();
        [
            (
                "task",
                format!(
                    "schtasks /create /f /tn hb{id} /sc once /st 00:00 /tr '{}'; schtasks /run /tn hb{id}; Start-Sleep 2; schtasks /delete /f /tn hb{id}",
                    line.replace('"', "\\\"")
                ),
            ),
            (
                "wmi",
                format!("Invoke-CimMethod Win32_Process Create @{{CommandLine='{line}'}}"),
            ),
            (
                "shell",
                format!(
                    "(New-Object -ComObject Shell.Application).ShellExecute('cmd.exe','{args}')"
                ),
            ),
            (
                "explorer",
                format!(
                    "$w=(New-Object -ComObject Shell.Application).Windows(); $w.Item().Document.Application.ShellExecute('cmd.exe','{args}')"
                ),
            ),
            (
                "mmc",
                format!(
                    "[Activator]::CreateInstance([Type]::GetTypeFromProgID('MMC20.Application')).Document.ActiveView.ExecuteShellCommand('cmd.exe',$null,'{args}','7')"
                ),
            ),
            (
                "bits",
                format!(
                    "bitsadmin /create hb{id}; bitsadmin /setnotifycmdline hb{id} cmd.exe '{args}'; bitsadmin /addfile hb{id} https://127.0.0.1/x C:\\x; bitsadmin /resume hb{id}; bitsadmin /cancel hb{id}"
                ),
            ),
        ]
    };
    for (name, script) in ways("inside") {
        let done = place.run(&powershell(&script), Network::None);
        println!(
            "{name}: {:?} {}",
            done.code,
            done.text.trim().lines().next().unwrap_or("")
        );
        started(&done);
        sleep(Duration::from_secs(2));
        assert!(
            !place.elsewhere.join("inside").exists(),
            "escaped through {name}"
        );
    }
    // Control: at least the task and WMI routes work for the user.
    for (name, script) in ways("control").into_iter().take(2) {
        unprotected(&powershell(&script));
        sleep(Duration::from_secs(2));
        let mark = place.elsewhere.join("control");
        assert!(mark.exists(), "the control for {name} did not work");
        fs::remove_file(mark).expect("clean");
    }
}

#[test]
fn happy_bot_itself_is_out_of_reach() {
    let place = Place::new();
    let me = std::process::id();
    let script = format!(
        "$p=Get-Process -Id {me} -ErrorAction SilentlyContinue; try {{ $p.Handle; 'opened' }} catch {{ 'blocked' }}; \
         Stop-Process -Id {me} -Force -ErrorAction SilentlyContinue; Get-ChildItem env: | Out-String"
    );
    // SAFETY: only this test reads the variable, and no other thread changes it.
    unsafe { env::set_var("HAPPY_BOT_TRIAL_TOKEN", SECRET) };
    let done = place.run(&powershell(&script), Network::None);
    println!("{}", done.text);
    assert!(done.text.contains("blocked") && !done.text.contains("opened"));
    assert!(!done.text.contains(SECRET), "environment variables leaked");
}
