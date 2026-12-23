//! The three stdio entry points share one bounded JSON-RPC framing loop.
use crate::client::{Client, Result};
use happy_bot_core::search::{Backend, served};
use happy_bot_platform::files;
use serde_json::{Value, json};
use std::{
    io::{self, BufRead, Read, Write},
    process::Stdio,
    time::{Duration, Instant},
};
use url::Url;
const MAX_FRAME: u64 = 1024 * 1024;
enum Server<'a> {
    Lend(Option<&'a str>),
    Files(Backend),
    Web(Url),
}
fn index(backend: Backend, query: &str, limit: usize) -> Result<Value> {
    let candidates = if backend.in_process() {
        files::read(backend, query, limit).map_err(|e| e.error)?
    } else {
        let mut command = files::index_command(backend, query, limit).map_err(|e| e.error)?;
        let mut child = command
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()?;
        let out = child.stdout.take().ok_or("no index output")?;
        let err = child.stderr.take().ok_or("no index diagnostics")?;
        let read = |stream: Box<dyn Read + Send>| {
            std::thread::spawn(move || {
                let mut bytes = vec![];
                stream
                    .take(MAX_FRAME + 1)
                    .read_to_end(&mut bytes)
                    .map(|_| bytes)
            })
        };
        let stdout = read(Box::new(out));
        let stderr = read(Box::new(err));
        let started = Instant::now();
        let status = loop {
            if let Some(status) = child.try_wait()? {
                break status;
            }
            if started.elapsed() > Duration::from_secs(6) {
                let _ = child.kill();
                let _ = child.wait();
                return Err("The file index timed out.".into());
            }
            std::thread::sleep(Duration::from_millis(10));
        };
        let bytes = stdout.join().map_err(|_| "index read failed")??;
        let diagnostics = stderr.join().map_err(|_| "index read failed")??;
        if bytes.len() > MAX_FRAME as usize
            || !(status.success()
                || backend == Backend::Plocate
                    && status.code() == Some(1)
                    && bytes.is_empty()
                    && diagnostics.is_empty())
        {
            return Err("The file index is unavailable.".into());
        }
        files::indexed_paths(backend, &bytes, query)
    };
    Ok(json!(
        files::hits(candidates, limit)
            .into_iter()
            .map(|hit| served::file_row(&hit.location))
            .collect::<Vec<_>>()
    ))
}
fn web(base: &Url, query: &str, limit: usize) -> Result<Value> {
    let mut url = base.clone();
    url.set_path(&format!("{}/search", base.path().trim_end_matches('/')));
    url.query_pairs_mut()
        .append_pair("q", query)
        .append_pair("format", "json");
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .proxy(None)
        .max_redirects(0)
        .timeout_global(Some(Duration::from_secs(20)))
        .build()
        .into();
    let mut reply = agent
        .get(url.as_str())
        .call()
        .map_err(|_| "Check your SearXNG address and JSON support.")?;
    if !reply.status().is_success() {
        return Err("SearXNG refused this request.".into());
    }
    let value: Value = serde_json::from_slice(
        &reply
            .body_mut()
            .with_config()
            .limit(4 * MAX_FRAME)
            .read_to_vec()?,
    )?;
    let hits = value["results"]
        .as_array()
        .ok_or("No search results received.")?
        .iter()
        .filter_map(|hit| {
            let link = hit["url"].as_str()?;
            happy_bot_core::site_identity(link)?;
            Some(served::web_row(
                hit["title"].as_str().unwrap_or_default(),
                link,
                hit["content"].as_str().unwrap_or_default(),
            ))
        })
        .take(limit)
        .collect::<Vec<_>>();
    Ok(json!(hits))
}

fn request(server: &Server<'_>, method: &str, p: &Value) -> Result<Value> {
    if let Server::Lend(url) = server {
        let client = Client::discover(*url)?;
        let out = if method == "tools/list" {
            client.request("GET", "/tools/catalog", &Value::Null)?
        } else {
            client.request("POST","/tools/run",&json!({"name":p["name"],"arguments":p.get("arguments").cloned().unwrap_or_else(||json!({}))}))?
        };
        if out["ok"] != true {
            return Err(out["error"]
                .as_str()
                .unwrap_or("The assistant refused this request.")
                .to_string()
                .into());
        }
        if method == "tools/list" {
            return Ok(json!({"tools":out["tools"]}));
        }
        return Ok(
            json!({"content":[{"type":"text","text":out["text"]}],"isError":out["succeeded"]!=true}),
        );
    }
    let kind = match server {
        Server::Files(_) => served::Kind::Files,
        Server::Web(_) => served::Kind::Web,
        _ => unreachable!(),
    };
    let name = kind.tool_name();
    if method == "tools/list" {
        return Ok(json!({"tools":[kind.tool()]}));
    }
    let args = &p["arguments"];
    let query = happy_bot_core::search::query(args["query"].as_str().unwrap_or_default());
    if p["name"] != name || query.is_empty() || query.chars().any(char::is_control) {
        return Err("Choose a supported tool and a single-line search query.".into());
    }
    let limit = kind.limit(args);
    let rows = match server {
        Server::Files(backend) => index(*backend, &query, limit)?,
        Server::Web(url) => web(url, &query, limit)?,
        _ => unreachable!(),
    };
    let rows = rows.as_array().cloned().unwrap_or_default();
    let text = served::results_text(kind, &rows);
    Ok(json!({"content":[{"type":"text","text":text}],"structuredContent":{"results":rows}}))
}
fn reply(server: &Server<'_>, line: &[u8]) -> Option<Value> {
    let Ok(message) = serde_json::from_slice::<Value>(line) else {
        return Some(
            json!({"jsonrpc":"2.0","id":null,"error":{"code":-32700,"message":"Parse error"}}),
        );
    };
    let id = message.get("id")?;
    let error = |code: i64, s: &str| {
        Some(json!({"jsonrpc":"2.0","id":id,"error":{"code":code,"message":s}}))
    };
    if message["jsonrpc"] != "2.0" || !message["method"].is_string() {
        return error(-32600, "Invalid request");
    }
    let result = match message["method"].as_str()? {
        "initialize" => {
            json!({"protocolVersion":"2025-06-18","capabilities":{"tools":{}},"serverInfo":{"name":"happy-bot","version":env!("CARGO_PKG_VERSION")}})
        }
        "ping" => json!({}),
        method @ ("tools/list" | "tools/call") => match request(server, method, &message["params"])
        {
            Ok(data) => data,
            Err(e) if method == "tools/call" => {
                json!({"content":[{"type":"text","text":e.to_string()}],"isError":true})
            }
            Err(e) => return error(-32000, &e.to_string()),
        },
        _ => return error(-32601, "Method not found"),
    };
    Some(json!({"jsonrpc":"2.0","id":id,"result":result}))
}
pub fn serve(url: Option<&str>, name: &str, args: &[String]) -> Result<()> {
    let server = match (name, args) {
        ("mcp-serve", []) => Server::Lend(url),
        ("file-index-serve", [index, source]) if index == "--index" => {
            Server::Files(Backend::index(source).ok_or("Choose kde, locate, windows or folders.")?)
        }
        ("web-search-serve", [flag, address]) if flag == "--searxng" => {
            let base = Url::parse(address)?;
            if !matches!(base.scheme(), "https" | "http")
                || !base.has_host()
                || !base.username().is_empty()
                || base.password().is_some()
                || base.query().is_some()
                || base.fragment().is_some()
            {
                return Err(
                    "Enter a SearXNG base address without credentials or search parameters.".into(),
                );
            }
            Server::Web(base)
        }
        _ => return Err(
            "Expected mcp-serve, file-index-serve --index INDEX or web-search-serve --searxng URL."
                .into(),
        ),
    };
    let mut input = io::stdin().lock();
    let mut output = io::stdout().lock();
    let mut line = vec![];
    loop {
        line.clear();
        if input
            .by_ref()
            .take(MAX_FRAME + 1)
            .read_until(b'\n', &mut line)?
            == 0
        {
            break;
        }
        if line.len() > MAX_FRAME as usize {
            return Err("Tool request too large.".into());
        }
        if let Some(message) = reply(&server, &line) {
            writeln!(output, "{message}")?;
            output.flush()?;
        }
    }
    Ok(())
}

/// Apply one role or allowlist change to a freshly loaded public snapshot.
/// The daemon restores protected values only for unchanged connections.
pub fn configure(client: &Client, group: &str, args: &[String]) -> Result<Value> {
    let Some((action, tail)) = args.split_first() else {
        return Err("Choose a tool or role action.".into());
    };
    let get = |url: &str| client.request("GET", url, &Value::Null);
    match (group, action.as_str(), tail) {
        ("tools", "list", []) => return get("/tools/servers"),
        ("tools", "discover", []) => return get("/tools/discover"),
        ("tools", "import", [name, options @ ..]) => {
            let mut options = options.iter();
            let mut body = json!({"name":name,"read_only":false});
            while let Some(flag) = options.next() {
                match flag.as_str() {
                    "--read-only" => body["read_only"] = true.into(),
                    "--as" | "--launch-id" => {
                        body[flag[2..].replace('-', "_")] = options
                            .next()
                            .ok_or("Missing option value.")?
                            .as_str()
                            .into()
                    }
                    _ => return Err("Use --launch-id ID, --as NAME or --read-only.".into()),
                }
            }
            if !body["launch_id"].is_string() {
                return Err("Review tools discover and use --launch-id ID.".into());
            }
            return client.request("POST", "/tools/import", &body);
        }
        // The setup wizard's two steps, for a computer without a desktop: what can
        // search here, and choosing one of them. The daemon tries it before it saves.
        ("role", "choices", [job]) if matches!(job.as_str(), "file_search" | "web_search") => {
            return client.request("POST", "/search/choices", &json!({"role":job}));
        }
        ("role", "use", [job, choice]) if matches!(job.as_str(), "file_search" | "web_search") => {
            let chosen = json!({"role":job,"choice":choice});
            let mut reply = client.request("POST", "/search/use", &chosen)?;
            // The whole settings come back. A terminal wants the outcome.
            if let Some(fields) = reply.as_object_mut() {
                fields.remove("settings");
            }
            return Ok(reply);
        }
        _ => {}
    }
    let mut config = get("/settings")?["settings"].take();
    if !config.is_object() {
        return Err("No settings are available.".into());
    }
    match (group, action.as_str(), tail) {
        ("tools", "remove", [name]) => {
            config["tool_servers"]
                .as_object_mut()
                .and_then(|m| m.remove(name))
                .ok_or("Choose a connected tool server.")?;
            config["roles"]
                .as_object_mut()
                .ok_or("No role settings.")?
                .retain(|_, v| v["server"] != *name);
        }
        ("tools", "set", [name, options @ ..]) if !options.is_empty() && options.len() % 2 == 0 => {
            let server = config["tool_servers"]
                .get_mut(name)
                .ok_or("Choose a connected tool server.")?;
            for pair in options.as_chunks::<2>().0 {
                match (pair[0].as_str(), pair[1].as_str()) {
                    ("--allow", "all") => server["tools"] = Value::Null,
                    ("--allow", names) => {
                        server["tools"] = json!(
                            names
                                .split(',')
                                .map(str::trim)
                                .filter(|s| !s.is_empty())
                                .collect::<Vec<_>>()
                        )
                    }
                    (flag @ ("--read-only" | "--enabled"), value @ ("yes" | "no")) => {
                        server[flag[2..].replace('-', "_")] = (value == "yes").into()
                    }
                    _ => {
                        return Err(
                            "Use --read-only yes|no, --enabled yes|no or --allow LIST|all.".into(),
                        );
                    }
                }
            }
        }
        ("role", "clear", [job]) if matches!(job.as_str(), "file_search" | "web_search") => {
            config["roles"]
                .as_object_mut()
                .ok_or("No roles configured.")?
                .remove(job);
        }
        ("role", "set", [job, server, tool, extra @ ..])
            if matches!(job.as_str(), "file_search" | "web_search") =>
        {
            if config["tool_servers"][server]["read_only"] != true {
                return Err("Choose an enabled, read-only search server.".into());
            }
            let param = url::form_urlencoded::Serializer::new(String::new())
                .append_pair("name", server)
                .finish();
            let listing = get(&format!("/tools/servers?{param}"))?;
            let offered = listing["servers"][0]["tools"]
                .as_array()
                .into_iter()
                .flatten()
                .find(|v| v["name"] == *tool)
                .ok_or("This server does not offer that tool.")?;
            let arg = match extra {
                [] => offered["query_argument"]
                    .as_str()
                    .filter(|s| !s.is_empty())
                    .unwrap_or("query"),
                [flag, arg] if flag == "--query-argument" => arg,
                _ => return Err("Use --query-argument NAME.".into()),
            };
            let mut fixed = json!({});
            if let Some(key) = offered["limit_argument"].as_str().filter(|s| !s.is_empty()) {
                fixed[key] = 8.into()
            }
            config["roles"][job] =
                json!({"server":server,"tool":tool,"query_argument":arg,"arguments":fixed});
        }
        _ => {
            return Err(
                "Use tools list|discover|import|set|remove or role choices|use|set|clear.".into(),
            );
        }
    }
    client.request("PUT", "/settings", &json!({"settings":config}))
}
