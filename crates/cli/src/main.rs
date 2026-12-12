//! Command-line and desktop entry point for the logged-in user.
#[cfg(target_os = "linux")]
mod app;
#[cfg(target_os = "linux")]
mod client;

// Qt sends one JSON object through a pipe. File names, queries and the daemon
// credential never have to be embedded in a command line or generated QML.
#[cfg(target_os = "linux")]
fn ui_request(url: Option<&str>) -> client::Result<serde_json::Value> {
    use std::io::Read;
    let mut bytes = Vec::new();
    std::io::stdin().take(65537).read_to_end(&mut bytes)?;
    if bytes.len() > 65536 {
        return Err("request too large".into());
    }
    let request: serde_json::Value = serde_json::from_slice(&bytes)?;
    let text = request["text"].as_str().unwrap_or_default();
    let cli = client::Client::discover(url.or(request["url"].as_str().filter(|v| !v.is_empty())))?;
    match request["operation"].as_str() {
        Some("status") => cli.status(),
        Some("search") => cli.search(text, 8),
        Some("quick") => cli.quick(text),
        Some("open") => cli.open(
            text,
            Some(request["id"].as_str().ok_or("Missing file identity")?),
        ),
        Some("activate") => cli.activate(&request["action"]),
        _ => Err("unknown desktop request".into()),
    }
}

#[cfg(target_os = "linux")]
fn run() -> client::Result<()> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    let (url, args) = match args.as_slice() {
        [flag, url, rest @ ..] if flag == "--url" => (Some(url.as_str()), rest),
        args => (None, args),
    };
    if args == ["app"] {
        return app::start(url);
    }
    if args == ["ui-request"] {
        let response = ui_request(url).unwrap_or_else(|e| happy_bot_core::error(&e.to_string()));
        println!("{response}");
        return Ok(());
    }
    let Some((command, arguments)) = args.split_first() else {
        return Err(USAGE.into());
    };
    let result = match (command.as_str(), arguments) {
        ("status", []) => client::Client::discover(url)?.status()?,
        ("search", [flag, n, text @ ..]) if flag == "--limit" && !text.is_empty() => {
            client::Client::discover(url)?.search(&text.join(" "), n.parse()?)?
        }
        ("search", text) if !text.is_empty() => {
            client::Client::discover(url)?.search(&text.join(" "), 8)?
        }
        ("open", [path]) => client::Client::discover(url)?.open(path, None)?,
        _ => return Err(USAGE.into()),
    };
    println!("{}", serde_json::to_string_pretty(&result)?);
    if result["status"] == "recovery" {
        return Err("fix config.json and restart the session daemon".into());
    }
    Ok(())
}
#[cfg(target_os = "linux")]
const USAGE: &str =
    "usage: happy-bot [--url URL] app | status | search [--limit N] QUERY | open PATH";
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
