//! Authenticated loopback daemon for the logged-in Happy Bot desktop session.
#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "linux")]
mod runtime;
#[cfg(target_os = "linux")]
fn main() -> std::process::ExitCode {
    match linux::run() {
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
