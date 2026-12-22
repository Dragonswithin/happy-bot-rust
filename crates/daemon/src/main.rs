//! Process entry for the logged-in session daemon.
//!
//! `session` reads command line and environment options, owns the listener and cleans up its
//! publication on shutdown. This entry reports startup or serving errors on stderr and
//! returns failure to the caller.
#![cfg_attr(
    windows,
    expect(
        dead_code,
        reason = "tools and services that Windows does not have yet use it"
    )
)]
mod runtime;
mod session;
fn main() -> std::process::ExitCode {
    match session::run() {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("happy-bot-daemon: {e}");
            std::process::ExitCode::FAILURE
        }
    }
}
