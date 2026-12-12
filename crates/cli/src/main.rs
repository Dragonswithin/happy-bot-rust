//! Command-line and desktop entry point for the logged-in user.
#[cfg(target_os = "linux")]
mod client;

#[cfg(target_os = "linux")]
fn run() -> client::Result<()> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    let (url, args) = match args.as_slice() {
        [flag, url, rest @ ..] if flag == "--url" => (Some(url.as_str()), rest),
        args => (None, args),
    };
    if args != ["status"] {
        return Err("usage: happy-bot [--url URL] status".into());
    }
    let health = client::Client::discover(url)?.status()?;
    println!("{}", serde_json::to_string_pretty(&health)?);
    if health["status"] == "recovery" {
        return Err("fix config.json and restart the session daemon".into());
    }
    Ok(())
}
#[cfg(target_os = "linux")]
fn main() -> std::process::ExitCode {
    match run() {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("happy-bot: {e}");
            std::process::ExitCode::FAILURE
        }
    }
}
#[cfg(not(target_os = "linux"))]
fn main() {
    eprintln!("Desktop session discovery is pending for this platform.");
    std::process::exit(1)
}
