//! Process entry for the logged-in session daemon.
//!
//! The Linux implementation reads CLI and environment options, owns the listener and cleans
//! up its publication on shutdown. This entry reports startup or serving errors on stderr
//! and returns failure to the caller. Windows currently reports its unsupported session
//! backend without opening any listener or creating discovery files.
#[cfg(target_os = "linux")]
mod runtime;
#[cfg(target_os = "linux")]
mod session;
#[cfg(target_os = "linux")]
fn main() -> std::process::ExitCode {
    match session::run() {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("happy-bot-daemon: {e}");
            std::process::ExitCode::FAILURE
        }
    }
}
#[cfg(not(target_os = "linux"))]
fn main() {
    eprintln!("Desktop daemon support is pending for this platform.");
    std::process::exit(1)
}
