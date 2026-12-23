//! Process entry for the logged-in session daemon.
//!
//! `session` reads command line and environment options, owns the listener and cleans up its
//! publication on shutdown. This entry reports startup or serving errors on stderr and
//! returns failure to the caller. On Windows the program also starts itself as the starter of
//! a protected command (`happy_bot_platform::protection`) and as the reader of a document
//! (`happy_bot_platform::documents`), which end before any of that.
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
    #[cfg(windows)]
    if let Some(code) = happy_bot_platform::documents::serve() {
        std::process::exit(code);
    }
    #[cfg(all(windows, feature = "commands"))]
    if let Some(code) = happy_bot_platform::protection::serve() {
        std::process::exit(code);
    }
    match session::run() {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("happy-bot-daemon: {e}");
            std::process::ExitCode::FAILURE
        }
    }
}
