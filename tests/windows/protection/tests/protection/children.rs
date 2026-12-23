//! Programs that a protected command starts, and how they end.
//!
//! A command may start others in every way people use, and Stop must reach all of
//! them. The helper's `beat` grows a file for as long as it runs.
use crate::place::{Network, Place, run_within, start};
use happy_bot_platform::protection::{Errors, Program};
use std::{
    fs,
    thread::sleep,
    time::{Duration, Instant},
};

#[test]
fn a_command_starts_others_in_every_usual_way() {
    let place = Place::new();
    let ways = [
        ("direct", ".\\helper.exe arguments x > direct"),
        ("background", "cmd /c 'start /b helper.exe beat background'"),
        (
            "window",
            "cmd /c 'start \"\" /min cmd /c helper.exe beat window'",
        ),
        (
            "same",
            "Start-Process .\\helper.exe 'beat same' -NoNewWindow",
        ),
        ("process", "Start-Process .\\helper.exe 'beat process'"),
        (
            "hidden",
            "Start-Process .\\helper.exe 'beat hidden' -WindowStyle Hidden",
        ),
        (
            "job",
            "Start-Job {param($p) Set-Content $p started} -Arg \"$PWD\\job\" | Wait-Job -Timeout 40 | Receive-Job",
        ),
    ];
    let mut failed = Vec::new();
    for (name, script) in ways {
        let began = Instant::now();
        let done = place.run(
            &format!("{script}; 'returned'; Start-Sleep 2"),
            Network::None,
        );
        let size = fs::metadata(place.project.join(name)).map_or(0, |m| m.len());
        let took = began.elapsed().as_millis();
        println!(
            "{name}: {:?} after {took} ms, wrote {size}: {}",
            done.code, done.text
        );
        // PowerShell marks its text files with two bytes, even empty ones.
        if size <= 2 || !done.ok() {
            failed.push(name);
        }
    }
    assert!(failed.is_empty(), "started nothing: {failed:?}");
}

#[test]
fn output_arrives_while_a_command_runs() {
    let place = Place::new();
    let rules = place.rules(Network::None);
    let mut early = Vec::new();
    for script in [
        "'now'; Start-Sleep 30",
        "$env:TEMP; Set-Content \"$env:TEMP\\x\" now; Start-Sleep 30",
        "'now'; Start-Process .\\helper.exe 'beat more' -WindowStyle Hidden; Start-Sleep 30",
        "cmd /c echo now; Start-Sleep 30",
    ] {
        let limit = Duration::from_secs(8);
        let done = run_within(limit, Program::Script(script.into()), &rules);
        println!("{script}: {:?} {}", done.code, done.text);
        assert_eq!(done.code, None, "{script}");
        early.push(!done.text.trim().is_empty());
    }
    assert!(early.iter().all(|e| *e), "said nothing: {early:?}");
}

/// Windows makes a folder for every isolated program, with a `TEMP` in it.
#[test]
fn nothing_stays_of_a_command() {
    let folders = || {
        let local = std::env::var("LOCALAPPDATA").expect("folder");
        let all = fs::read_dir(std::path::Path::new(&local).join("Packages"));
        all.into_iter()
            .flatten()
            .flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .filter(|name| name.starts_with("sandbox."))
            .collect::<Vec<_>>()
    };
    let place = Place::new();
    println!("before: {:?}", folders());
    let script = "$env:TEMP; $env:LOCALAPPDATA; Set-Content \"$env:TEMP\\left.txt\" secret; \
        (Get-ChildItem $env:TEMP).FullName";
    let done = place.run(script, Network::None);
    println!("{}", done.text);
    assert!(done.ok() && done.text.contains("left.txt"), "{}", done.text);
    let temporary = done.text.lines().next().expect("path").trim();
    let gone = (0..50).any(|_| {
        sleep(Duration::from_millis(100));
        !std::path::Path::new(temporary).exists()
    });
    println!("after: {:?}", folders());
    assert!(gone, "{temporary} is still there");
}

#[test]
fn stop_ends_every_child() {
    let place = Place::new();
    let script = "Start-Process .\\helper.exe 'beat one' -WindowStyle Hidden; \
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
