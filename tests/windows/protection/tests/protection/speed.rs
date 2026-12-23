//! How long a protected program takes to start, and what makes it slow.
//!
//! A person waits for every command, so `a_start_is_quick` sets a limit. The
//! measurements of `what_a_start_waits_for` change one thing at a time and only
//! print. They are for a computer on which a start turns out to be slow:
//! `cargo test -- --ignored --nocapture what_a_start_waits_for`.
use crate::place::{Network, Place, run};
use happy_bot_platform::protection::{Program, Rules};
use std::{
    path::PathBuf,
    process::Command,
    time::{Duration, Instant},
};

fn system(name: &str) -> PathBuf {
    let folder = std::env::var_os("SystemRoot").expect("Windows folder");
    PathBuf::from(folder).join("System32").join(name)
}
fn direct(path: PathBuf, words: &[&str]) -> Program {
    Program::Direct {
        path,
        arguments: words.iter().map(|w| w.to_string()).collect(),
    }
}
const PLAIN: [&str; 5] = [
    "-NoProfile",
    "-NonInteractive",
    "-ExecutionPolicy",
    "Bypass",
    "-Command",
];
fn powershell(script: &str) -> Program {
    let words = [&PLAIN[..], &[script]].concat();
    direct(system("WindowsPowerShell\\v1.0\\powershell.exe"), &words)
}

#[test]
fn a_start_is_quick() {
    let place = Place::new();
    // The first start on a computer also fills caches of Windows.
    assert!(place.run("'warm'", Network::None).ok());
    let began = Instant::now();
    assert!(place.run("Get-ChildItem", Network::None).ok());
    let took = began.elapsed();
    println!("a command took {took:?}");
    assert!(
        took < Duration::from_secs(10),
        "a command starts too slowly"
    );
}

#[test]
#[ignore = "only measures"]
fn what_a_start_waits_for() {
    let place = Place::new();
    let timed = |name: &str, program: Program, rules: &Rules| {
        let began = Instant::now();
        let done = run(program, rules);
        let took = began.elapsed().as_millis();
        let said = done.text.trim().lines().last().unwrap_or("").to_owned();
        println!("{took:>7} ms  {:?}  {name}: {said}", done.code);
    };
    let began = Instant::now();
    let control = Command::new(system("WindowsPowerShell\\v1.0\\powershell.exe"))
        .args(PLAIN)
        .arg("Get-ChildItem | Out-Null")
        .status();
    println!(
        "{:>7} ms  {control:?}  without protection",
        began.elapsed().as_millis()
    );

    let rules = place.rules(Network::None);
    let helper = || direct(place.project.join("helper.exe"), &["arguments", "x"]);
    timed("a small program", helper(), &rules);
    timed(
        "cmd",
        direct(system("cmd.exe"), &["/d", "/c", "ver"]),
        &rules,
    );
    timed("PowerShell, nothing to do", powershell("exit 0"), &rules);
    timed("the same again", powershell("exit 0"), &rules);
    // PowerShell's own account of its start.
    let since = "'{0:n0} ms since the process began' -f ([DateTime]::Now - [Diagnostics.Process]::GetCurrentProcess().StartTime).TotalMilliseconds";
    timed("until its first line", powershell(since), &rules);
    timed("a cmdlet", powershell("Get-ChildItem | Out-Null"), &rules);
    let script = |text: &str| Program::Script(text.into());
    timed(
        "as a command of Happy Bot",
        script("Get-ChildItem | Out-Null"),
        &rules,
    );
    timed(
        "a command of another module",
        script("Get-CimInstance -ClassName x -ErrorAction 0"),
        &rules,
    );
    timed(
        "an unknown command",
        script("happy-bot-no-such-command"),
        &rules,
    );
    let with = |name: &str, value: String| {
        let mut rules = place.rules(Network::None);
        rules.variables.insert(name.into(), value);
        rules
    };
    // The program cannot write here.
    let closed = place.elsewhere.to_str().expect("Unicode path").to_owned();
    timed(
        "TEMP is closed",
        powershell("exit 0"),
        &with("TEMP", closed),
    );
    let modules = std::env::var("PSModulePath").unwrap_or_default();
    timed(
        "all module folders",
        script("happy-bot-no-such-command"),
        &with("PSModulePath", modules),
    );
    // PowerShell saves its index of all modules ten seconds after it made it.
    let index = place.project.join("index");
    let kept = with(
        "PSModuleAnalysisCachePath",
        index.to_str().expect("Unicode path").to_owned(),
    );
    timed(
        "making an index",
        script("Get-Command | Out-Null; Start-Sleep 14"),
        &kept,
    );
    println!("{:?}", std::fs::metadata(&index).map(|about| about.len()));
    timed(
        "an unknown command with it",
        script("happy-bot-no-such-command"),
        &kept,
    );
    let mut open = place.rules(Network::None);
    open.hidden.clear();
    timed("nothing hidden", powershell("exit 0"), &open);
    timed(
        "with internet",
        powershell("exit 0"),
        &place.rules(Network::Internet),
    );
}
