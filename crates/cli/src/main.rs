//! Command-line and desktop entry point for the logged-in user.
mod app;
mod chat;
mod client;
mod config;
mod eval;
mod jobs;
mod mcp;
mod phone;
mod services;
#[cfg(windows)]
mod session;

// Qt sends one JSON object through a pipe. File names, queries and the daemon
// credential never have to be embedded in a command line or generated QML.
fn ui_request(url: Option<&str>) -> client::Result<serde_json::Value> {
    use std::io::Read;
    let mut bytes = Vec::new();
    std::io::stdin()
        .take(8 * 1024 * 1024 + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() > 8 * 1024 * 1024 {
        return Err("request too large".into());
    }
    let request: serde_json::Value = serde_json::from_slice(&bytes)?;
    let text = request["text"].as_str().unwrap_or_default();
    let cli = client::Client::discover(url.or(request["url"].as_str().filter(|v| !v.is_empty())))?;
    match request["operation"].as_str() {
        Some("status") => cli.status(),
        Some("request") => cli.request(
            request["method"].as_str().unwrap_or_default(),
            request["path"].as_str().unwrap_or_default(),
            &request["body"],
        ),
        Some("ask") => {
            use std::io::Write;
            let mut stdout = std::io::stdout().lock();
            cli.ask(&request["body"], |event| {
                writeln!(stdout, "{event}")?;
                stdout.flush()?;
                Ok(())
            })?;
            Ok(serde_json::Value::Null)
        }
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

/// `happy-bot library update`, run monthly by the offline library timer. The
/// work needs no running daemon, so this executes the daemon binary installed
/// beside this one in its `library-update` mode, which prints the result.
fn library_update() -> client::Result<()> {
    #[cfg(target_os = "linux")]
    {
        use std::os::unix::process::CommandExt;
        let daemon = std::env::current_exe()?.with_file_name("happy-bot-daemon");
        Err(std::process::Command::new(daemon)
            .arg("library-update")
            .exec()
            .into())
    }
    #[cfg(windows)]
    Err("The offline library is not available on Windows yet.".into())
}

fn run() -> client::Result<()> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    let (url, args) = match args.as_slice() {
        [flag, url, rest @ ..] if flag == "--url" => (Some(url.as_str()), rest),
        args => (None, args),
    };
    if let [operation, rest @ ..] = args
        && operation == "app"
    {
        return app::start(url, rest);
    }
    if args == ["ui-request"] {
        let response = ui_request(url).unwrap_or_else(|e| happy_bot_core::error(&e.to_string()));
        if !response.is_null() {
            println!("{response}");
        }
        return Ok(());
    }
    let Some((command, arguments)) = args.split_first() else {
        return Err(USAGE.into());
    };
    let result = match (command.as_str(), arguments) {
        ("mcp-serve" | "file-index-serve" | "web-search-serve", args) => {
            return mcp::serve(url, command, args);
        }
        ("library", [action]) if action == "update" => return library_update(),
        ("reminder-due" | "task-reminder-due", args) => {
            let code = match command.as_str() {
                "reminder-due" => jobs::reminder_due(url, args)?,
                _ => jobs::task_reminder_due(url, args)?,
            };
            std::process::exit(code);
        }
        ("routine-check", args) => jobs::routine_check(url, args)?,
        ("tools" | "role", args) => mcp::configure(&client::Client::discover(url)?, command, args)?,
        ("endpoint", []) => {
            println!("{}", client::Client::discover(url)?.endpoint());
            return Ok(());
        }
        ("doctor", []) => return config::doctor(&client::Client::discover(url)?),
        ("export" | "import" | "model" | "folders" | "policy", args) => {
            config::run(&client::Client::discover(url)?, command, args)?
        }
        ("history", []) => client::Client::discover(url)?.request(
            "GET",
            "/conversations",
            &serde_json::Value::Null,
        )?,
        ("history", [id]) if chat::valid_id(id) => client::Client::discover(url)?.request(
            "GET",
            &format!("/conversation?id={id}"),
            &serde_json::Value::Null,
        )?,
        ("context", args) => {
            let kind = match args {
                [] => "combined",
                [flag, kind] if flag == "--kind" => kind.as_str(),
                [kind] => kind.strip_prefix("--kind=").ok_or(USAGE)?,
                _ => return Err(USAGE.into()),
            };
            if !matches!(kind, "combined" | "clipboard" | "window") {
                return Err("choose --kind combined, clipboard or window".into());
            }
            client::Client::discover(url)?.request(
                "GET",
                &format!("/context?kind={kind}"),
                &serde_json::Value::Null,
            )?
        }
        ("screenshot", []) => {
            client::Client::discover(url)?.request("POST", "/screenshot", &serde_json::json!({}))?
        }
        #[cfg(windows)]
        ("start", []) => session::start(url)?,
        #[cfg(windows)]
        ("stop", []) => session::stop(url)?,
        #[cfg(windows)]
        ("quit", []) => session::quit(url)?,
        ("status", []) => client::Client::discover(url)?.status()?,
        ("ask", args) => return chat::ask(&client::Client::discover(url)?, args),
        ("conversations" | "settings" | "spend", []) => client::Client::discover(url)?.request(
            "GET",
            &format!("/{command}"),
            &serde_json::Value::Null,
        )?,
        ("conversation", [id]) if chat::valid_id(id) => client::Client::discover(url)?.request(
            "GET",
            &format!("/conversation?id={id}"),
            &serde_json::Value::Null,
        )?,
        ("cancel", [id]) => client::Client::discover(url)?.request(
            "POST",
            "/cancel",
            &serde_json::json!({"conversation_id":id}),
        )?,
        ("search", [flag, n, text @ ..]) if flag == "--limit" && !text.is_empty() => {
            client::Client::discover(url)?.search(&text.join(" "), n.parse()?)?
        }
        ("search", text) if !text.is_empty() => {
            client::Client::discover(url)?.search(&text.join(" "), 8)?
        }
        ("open", [path]) => client::Client::discover(url)?.open(path, None)?,
        ("eval", args) => {
            return if eval::run(&client::Client::discover(url)?, args)? {
                Ok(())
            } else {
                Err("some requests did not pass".into())
            };
        }
        // Happy Bot's own SearXNG. Update and remove print a sentence like
        // the reference; status prints the recorded state as JSON.
        ("searxng", [action]) if matches!(action.as_str(), "status" | "update" | "remove") => {
            let reply = client::Client::discover(url)?.request(
                "POST",
                "/searxng",
                &serde_json::json!({"action":action}),
            )?;
            if action != "status" && reply["ok"] != false {
                println!("{}", reply["message"].as_str().unwrap_or_default());
                return Ok(());
            }
            reply
        }
        ("phone", args) => return phone::run(&client::Client::discover(url)?, args),
        ("homeassistant" | "immich" | "radicale", args) => {
            return services::run(&client::Client::discover(url)?, command, args);
        }
        _ => return Err(USAGE.into()),
    };
    println!("{}", serde_json::to_string_pretty(&result)?);
    if result["ok"] == false {
        return Err(result["error"]
            .as_str()
            .unwrap_or("request failed")
            .to_string()
            .into());
    }
    if result["status"] == "recovery" {
        return Err("fix config.json and restart the session daemon".into());
    }
    Ok(())
}
const USAGE: &str = "usage: happy-bot [--url URL] app [open|start|settings|setup|talk|fix|chat:ID] | status | start|stop|quit (Windows) | endpoint | doctor | model list|probe|add|use|remove|test|check | folders [NAME PATH] | policy [danger|changes|everything] | history [ID] | export FILE | import FILE | search [--limit N] QUERY | library update | open PATH | ask [--model NAME] [--conversation ID] [--workspace PATH] [--dry-run] [--json] MESSAGE | conversations | conversation ID | cancel ID | spend | settings | tools list|discover|import|set|remove | role choices|use|set|clear | mcp-serve | file-index-serve --index kde|locate|folders | web-search-serve --searxng URL | searxng status|update|remove | reminder-due alarm|reminder [--] TEXT | task-reminder-due ID STAMP | routine-check --kind network|battery --value VALUE NAME | eval [--model NAME] | homeassistant|immich status|update|remove [--delete-data] | radicale status|remove | phone status|on|off|pause [MINUTES]|resume|pair|allow ID chat|approve|danger|tools on|off|remove ID|relay [test|off]|address HOST[:PORT] [anyway]|address off";
fn main() -> std::process::ExitCode {
    match run() {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("happy-bot: {e}");
            std::process::ExitCode::FAILURE
        }
    }
}
