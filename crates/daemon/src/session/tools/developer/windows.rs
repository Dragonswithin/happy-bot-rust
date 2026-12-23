//! The developer tools with Windows itself, without starting other programs than
//! the editor. `linux.rs` offers the same functions.
//!
//! There is no `containers`: Docker's program would run without the protection
//! that every other program gets here.
use super::{Fault, Result, gate};
use crate::session::{actions, platform};
use happy_bot_platform::{
    process::detach,
    reach,
    running::{self, Mine},
};
use std::{
    env,
    fs::File,
    io::Read,
    net::IpAddr,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    time::{Duration, Instant},
};

pub(in crate::session) const NAMES: &[&str] = &[
    "processes",
    "stop_process",
    "network_check",
    "open_in_editor",
];
/// Long enough to tell a busy program from an idle one.
const MEASURE: Duration = Duration::from_millis(700);
/// The time in which programs are expected to close their windows.
const CLOSE: Duration = Duration::from_secs(4);
/// The desktop itself. Windows would ask to shut down, or lose the taskbar and the
/// windows of other programs.
const DESKTOP: &[&str] = &[
    "applicationframehost.exe",
    "ctfmon.exe",
    "dwm.exe",
    "explorer.exe",
    "runtimebroker.exe",
    "searchhost.exe",
    "shellexperiencehost.exe",
    "sihost.exe",
    "startmenuexperiencehost.exe",
    "svchost.exe",
    "taskhostw.exe",
    "textinputhost.exe",
];

/// The `count` programs that use the most memory or processor time.
pub(super) async fn processes(memory: bool, count: usize) -> Result<String> {
    gate::work(move || {
        let mut all = running::busiest(MEASURE)
            .map_err(|e| Fault::failed(format!("could not list the programs: {e}")))?;
        all.sort_by(|a, b| {
            let (memory_first, processor_first) =
                (b.memory.cmp(&a.memory), b.processor.total_cmp(&a.processor));
            if memory {
                memory_first
            } else {
                processor_first.then(memory_first)
            }
        });
        let mut lines = vec!["PID USER CPU% MEMORY PROGRAM".to_owned()];
        lines.extend(all.iter().take(count).map(|p| {
            format!(
                "{} {} {:.1} {} MB {}",
                p.pid,
                if running::is_mine(p.pid) {
                    "you"
                } else {
                    "system"
                },
                p.processor,
                p.memory / (1024 * 1024),
                p.name
            )
        }));
        Ok(lines.join("\n"))
    })
    .await
}
fn listed<'a>(programs: impl Iterator<Item = &'a Mine>) -> String {
    programs
        .map(|p| format!("{} ({})", p.name, p.pid))
        .collect::<Vec<_>>()
        .join(", ")
}
/// Stop the user's programs with this process ID or name, but never the daemon.
pub(super) async fn stop(target: &str) -> Result<String> {
    let target = target.to_owned();
    gate::work(move || stop_now(&target)).await
}
fn stop_now(target: &str) -> Result<String> {
    let me = std::process::id();
    let mut found = running::find(target)
        .map_err(|e| Fault::failed(format!("could not list the programs: {e}")))?;
    found.retain(|p| p.pid != me);
    let all = found.len();
    found.retain(|p| !DESKTOP.contains(&p.name.to_lowercase().as_str()));
    if all > 0 && found.is_empty() {
        return Err(Fault::denied(format!(
            "'{target}' belongs to the Windows desktop, which has to keep running"
        )));
    }
    // A browser is many programs. The one with the windows ends the others.
    if found.iter().any(Mine::has_windows) {
        found.retain(Mine::has_windows);
    }
    super::few(target, found.len())?;
    for program in &found {
        program.stop().map_err(|e| {
            Fault::denied(format!(
                "{} ({}) could not be stopped: {e}",
                program.name, program.pid
            ))
        })?;
    }
    let deadline = Instant::now() + CLOSE;
    let (ended, open): (Vec<_>, Vec<_>) = found
        .iter()
        .partition(|p| p.over(deadline.saturating_duration_since(Instant::now())));
    let mut lines = vec![];
    if !ended.is_empty() {
        lines.push(format!("Stopped: {}", listed(ended.into_iter())));
    }
    if !open.is_empty() {
        lines.push(format!(
            "Asked to close, but still running: {}. A window may be asking about unsaved work.",
            listed(open.into_iter())
        ));
    }
    Ok(lines.join("\n"))
}
/// How three messages were answered.
pub(super) async fn ping(_: &str, address: IpAddr) -> Option<String> {
    let times = gate::work(move || {
        Ok((0..3)
            .filter_map(|_| reach::ping(address, Duration::from_secs(2)).ok()?)
            .collect::<Vec<_>>())
    })
    .await
    .ok()?;
    let average = times
        .iter()
        .sum::<Duration>()
        .checked_div(times.len() as u32)?;
    Some(format!(
        "{} of 3 messages answered, {} ms on average",
        times.len(),
        average.as_millis()
    ))
}

/// An editor that can go to a line, and the arguments for that.
fn editor(path: &Path, line: Option<u64>) -> Option<Command> {
    let installed = |root: &str, rest: &str| -> Option<PathBuf> {
        let file = PathBuf::from(env::var_os(root)?).join(rest);
        (file.is_absolute() && file.is_file()).then_some(file)
    };
    let studio = [
        ("LOCALAPPDATA", r"Programs\Microsoft VS Code\Code.exe"),
        ("ProgramFiles", r"Microsoft VS Code\Code.exe"),
    ];
    if let Some(program) = studio.iter().find_map(|(root, rest)| installed(root, rest)) {
        let mut command = Command::new(program);
        match line {
            Some(line) => command
                .arg("--goto")
                .arg(format!("{}:{line}", path.display())),
            None => command.arg(path),
        };
        return Some(command);
    }
    let mut command = Command::new(installed("ProgramFiles", r"Notepad++\notepad++.exe")?);
    if let Some(line) = line {
        command.arg(format!("-n{line}"));
    }
    command.arg(path);
    Some(command)
}
/// Whether an editor shows this file as text.
fn is_text(path: &Path) -> std::io::Result<bool> {
    let mut start = Vec::new();
    File::open(path)?.take(8192).read_to_end(&mut start)?;
    let wide = start.starts_with(&[0xff, 0xfe]) || start.starts_with(&[0xfe, 0xff]);
    Ok(!start.starts_with(b"%PDF-") && (wide || !start.contains(&0)))
}
/// Open an existing file for reading or editing. A script goes to the editor by
/// name, because opening it as other files are opened would run it.
pub(super) async fn edit(path: &Path, line: Option<u64>) -> Result<String> {
    let shown = path.display().to_string();
    let failed = |e: String| Fault::failed(format!("could not open {shown}: {e}"));
    let facts = path.metadata().map_err(|e| failed(e.to_string()))?;
    if !facts.is_file() {
        return Err(Fault::invalid(format!("{shown} is not a file")));
    }
    let file = path.to_owned();
    if !gate::work(move || is_text(&file).map_err(|e| Fault::failed(e.to_string()))).await? {
        if platform::files::runs_code(path, &facts) {
            return Err(Fault::denied(format!(
                "{shown} is a program, not a document"
            )));
        }
        actions::launch(platform::files::desktop_opener(&path.to_string_lossy())?)
            .await
            .map_err(|_| failed("no application could open it".into()))?;
        return Ok(match line {
            Some(_) => format!("Opened {shown} (the application cannot go to a page)."),
            None => format!("Opened {shown}."),
        });
    }
    let (mut command, at) = match editor(path, line) {
        Some(command) => (command, line),
        None => {
            let system = env::var_os("SystemRoot").ok_or_else(|| failed("no editor".into()))?;
            let mut command = Command::new(Path::new(&system).join(r"System32\notepad.exe"));
            command.arg(path);
            (command, None)
        }
    };
    detach(&mut command)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| failed(e.to_string()))?;
    Ok(match (line, at) {
        (Some(line), Some(_)) => format!("Opened {shown} at line {line}."),
        (Some(_), None) => format!("Opened {shown} (Notepad cannot go to a line)."),
        _ => format!("Opened {shown}."),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_is_told_from_other_files() {
        let folder = tempfile::tempdir().unwrap();
        let is = |bytes: &[u8]| {
            let file = folder.path().join("file");
            std::fs::write(&file, bytes).unwrap();
            is_text(&file).unwrap()
        };
        assert!(is(b"") && is(b"print('hi')\r\n") && is(b"\xff\xfeh\0i\0"));
        assert!(!is(b"%PDF-1.7\n") && !is(b"MZ\x90\0\x03") && !is(b"PK\x03\x04\0"));
    }
}
