//! Run host programs for the application, software, phone and launcher tools.
//!
//! `run` mirrors the KDE reference's `desktop_context.run_command`: it never fails, and a
//! missing program, a timeout or an oversized reply come back as an unsuccessful `Ran` whose
//! `stderr` says why. `checked` mirrors `tools/power.run_checked`: a missing program, or a
//! nonzero exit with the program's own message, becomes a `Fault` the model sees verbatim.
//!
//! Programs are resolved on `PATH` by `platform::files::program`, run without a shell through
//! `process::run` (own process group, both pipes drained, killed on timeout or drop) and get
//! English messages (`LC_MESSAGES=C`) so replies parse the same in every locale. Callers
//! choose the timeout in seconds. Nothing here elevates privileges.
use super::super::{
    api::{Fault, Result},
    platform::files,
    process,
};

const OUTPUT_LIMIT: usize = 8 * 1024 * 1024;

pub(super) struct Ran {
    pub ok: bool,
    pub code: Option<i32>,
    pub stdout: String,
    pub stderr: String,
}

pub(super) fn installed(name: &str) -> bool {
    files::program(name).is_some()
}

pub(super) async fn run(args: &[&str], seconds: u64) -> Ran {
    let failed = |stderr: String| Ran {
        ok: false,
        code: None,
        stdout: String::new(),
        stderr,
    };
    let Some((name, rest)) = args.split_first() else {
        return failed("No program given.".into());
    };
    let Ok(mut cmd) = process::command(name) else {
        return failed(format!("No such file or directory: '{name}'"));
    };
    cmd.args(rest)
        .env_remove("LC_ALL")
        .env_remove("LANGUAGE")
        .env("LC_MESSAGES", "C");
    match process::run(&mut cmd, &[], OUTPUT_LIMIT, seconds).await {
        Ok(out) => Ran {
            ok: out.success,
            code: out.code,
            stdout: String::from_utf8_lossy(&out.stdout).into_owned(),
            stderr: String::from_utf8_lossy(&out.stderr).into_owned(),
        },
        Err(e) if e.code == "timeout" => failed(format!("timed out after {seconds}s")),
        Err(e) => failed(e.message),
    }
}

pub(super) async fn checked(args: &[&str], seconds: u64) -> Result<String> {
    let name = args.first().copied().unwrap_or_default();
    if !installed(name) {
        return Err(Fault::failed(format!(
            "the '{name}' command is not installed"
        )));
    }
    let ran = run(args, seconds).await;
    if !ran.ok {
        let reply = if ran.stderr.trim().is_empty() {
            ran.stdout.trim()
        } else {
            ran.stderr.trim()
        };
        return Err(Fault::failed(if reply.is_empty() {
            format!("{name} failed")
        } else {
            reply.to_owned()
        }));
    }
    Ok(ran.stdout.trim().to_owned())
}
