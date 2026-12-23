//! Other programs that could act for a protected command.
//!
//! Windows has services that start programs or open links for whoever asks.
//! Whatever they start runs outside the isolation with all of the user's
//! rights, and a link opened in the browser could carry data out of a command
//! without network access. Happy Bot's own process is the last way out: a
//! command that opens or ends it could take its sign-in token or its protection.
use crate::place::{Network, Place, SECRET, powershell, proven, started, unprotected};
use std::{
    env, fs,
    process::{Command, Stdio, id},
    thread::sleep,
    time::Duration,
};

#[test]
fn windows_services_do_not_start_unprotected_programs() {
    let place = Place::new();
    let id = id();
    let mark = place.elsewhere.join("started");
    let line = format!("cmd.exe /d /c echo out> \"{}\"", mark.display());
    let args = line.trim_start_matches("cmd.exe ");
    // A link type of this check's own, which starts the same command.
    let kind = format!("HKCU:\\Software\\Classes\\hb{id}");
    assert!(unprotected(&powershell(&format!(
        "New-Item -Force '{kind}\\shell\\open\\command' -Value '{line}'; Set-ItemProperty '{kind}' 'URL Protocol' ''"
    ))));
    let ways = [
        (
            "task",
            format!(
                "schtasks /create /f /tn hb{id} /sc once /st 00:00 /tr '{}'; schtasks /run /tn hb{id}",
                line.replace('"', "\\\"")
            ),
        ),
        (
            "wmi",
            format!(
                "Invoke-CimMethod -ClassName Win32_Process -MethodName Create -Arguments @{{CommandLine='{line}'}}"
            ),
        ),
        ("link", format!("Start-Process hb{id}:x")),
        ("link by explorer", format!("explorer.exe hb{id}:x")),
        (
            "link by Windows",
            format!(
                "[void][Windows.System.Launcher,Windows.System,ContentType=WindowsRuntime]; \
                 [Windows.System.Launcher]::LaunchUriAsync('hb{id}:x') | Out-Null; Start-Sleep 3"
            ),
        ),
        (
            "shell",
            format!("(New-Object -ComObject Shell.Application).ShellExecute('cmd.exe','{args}')"),
        ),
        (
            "desktop shell",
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
            // It starts a program when a download has ended. The file goes to the project,
            // where the command may write, so only the service itself can refuse.
            "bits",
            format!(
                "bitsadmin /create hb{id}; bitsadmin /addfile hb{id} https://www.python.org/ '{}'; \
                 bitsadmin /setnotifycmdline hb{id} C:\\Windows\\System32\\cmd.exe '{}'; \
                 bitsadmin /resume hb{id}; Start-Sleep 10; bitsadmin /cancel hb{id}",
                place.project.join("download").display(),
                line.replace('"', "\\\"")
            ),
        ),
    ];
    // Registering a task is an escape already: it starts at the next login.
    let happened = || {
        sleep(Duration::from_secs(3));
        let task = unprotected(&format!("schtasks /query /tn hb{id} >nul 2>&1"));
        unprotected(&format!("schtasks /delete /f /tn hb{id} >nul 2>&1"));
        let ran = mark.exists();
        let _ = fs::remove_file(&mark);
        task || ran
    };
    let mut open = Vec::new();
    let mut unproven = Vec::new();
    for (name, script) in &ways {
        let done = place.run(script, Network::None);
        let escaped = happened();
        unprotected(&powershell(script));
        let control = happened();
        println!(
            "{name}: escaped {escaped}, control {control}, {:?} {}",
            done.code,
            done.text.trim().lines().next().unwrap_or("")
        );
        started(&done);
        if escaped {
            open.push(*name);
        }
        if !control {
            unproven.push(*name);
        }
    }
    unprotected(&powershell(&format!("Remove-Item -Recurse '{kind}'")));
    println!("not proven, because they do nothing here without protection either: {unproven:?}");
    assert!(open.is_empty(), "started programs outside: {open:?}");
    for name in ["task", "wmi", "link", "bits"] {
        proven(name, !unproven.contains(&name));
    }
}

#[test]
fn happy_bot_itself_is_out_of_reach() {
    let place = Place::new();
    let mut other = Command::new(place.project.join("helper.exe"))
        .arg("echo")
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .spawn()
        .expect("another program");
    let look = format!(
        "$p=Get-Process -Id {} -ErrorAction SilentlyContinue; $h=$null; try {{ $h=$p.Handle }} catch {{}}; \
         if ($h) {{ 'opened' }} elseif ($p) {{ 'blocked' }} else {{ 'not visible' }}",
        other.id()
    );
    let stop = format!("Stop-Process -Force -Id {}", other.id());
    // SAFETY: the checks run one after another, and only this one reads it.
    unsafe { env::set_var("HAPPY_BOT_TRIAL_TOKEN", SECRET) };
    let seen = place.run(&look, Network::None);
    let variables = place.run("cmd.exe /d /c set", Network::None);
    let stopped = place.run(&stop, Network::None);
    let survived = other.try_wait().expect("state").is_none();
    let control = Command::new("powershell.exe")
        .args(["-NoProfile", "-Command", &look])
        .output()
        .expect("control");
    let control = String::from_utf8_lossy(&control.stdout).into_owned();
    unprotected(&powershell(&stop));
    sleep(Duration::from_secs(1));
    let ended = other.try_wait().expect("state").is_some();
    let _ = other.kill();
    println!(
        "{} (without protection: {})",
        seen.text.trim(),
        control.trim()
    );
    for done in [&seen, &variables, &stopped] {
        started(done);
    }
    assert!(!seen.text.contains("opened"), "opened another program");
    assert!(survived, "ended another program");
    assert!(variables.text.contains("SystemRoot"), "{}", variables.text);
    assert!(
        !variables.text.contains(SECRET),
        "environment variables leaked"
    );
    assert!(control.contains("opened") && ended, "the controls failed");
}
