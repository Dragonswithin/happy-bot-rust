//! Only an explicit choice runs a probe. Save the exact tested configuration
//! if the source and policy are still current when the response arrives.
use super::{discovery, mcp, searxng};
use crate::session::{
    Session,
    api::{self, Fault, Input, Result},
    network, platform, preferences,
};
use happy_bot_core::{
    Settings, loopback,
    schema::{Config, ToolServer},
    search::Backend,
};
use happy_bot_platform::files;
use serde_json::{Value, json};
use std::{sync::Arc, time::Duration};

const FILES: &str = "file_search";
const WEB: &str = "web_search";
const INDEXES: [(&str, &str, &str, &str); 4] = [
    (
        "kde",
        "kde_file_search",
        "KDE's file search",
        "Find files by name and by words in documents using the KDE index.",
    ),
    (
        "locate",
        "file_names",
        "File names on this computer",
        "Use the existing plocate database to find files by name.",
    ),
    (
        "windows",
        "windows_search",
        "Windows Search",
        "Find files by name and by words in documents using the index Windows keeps.",
    ),
    (
        "folders",
        "folder_search",
        "Simple file name search",
        "Look through home folders by name. This can be slower than an index.",
    ),
];
fn built_in(id: &str, target: &str) -> Value {
    let args = if id == "web-search-serve" {
        ["web-search-serve", "--searxng", target]
    } else {
        ["file-index-serve", "--index", target]
    };
    json!({"command":"happy-bot","args":args,"enabled":true,"read_only":true,"approve_each_call":false})
}
fn pick(id: &str, title: &str, detail: &str, privacy: &str) -> Value {
    json!({"id":id,"kind":id.split(':').next(),"title":title,"detail":detail,"privacy":privacy,"ready":true,"inputs":[],"problem":"","recommended":false})
}
/// What the SearXNG choice can offer, read before the blocking list is built.
struct Offer {
    installed: bool,
    ready: bool,
    download: &'static str,
    contact: String,
}
impl Offer {
    async fn read() -> Self {
        let state = searxng::state();
        Self {
            installed: searxng::installed(),
            ready: !searxng::describe_download().await.is_empty(),
            download: searxng::describe_download().await,
            contact: state["contact"]
                .as_str()
                .unwrap_or_default()
                .trim_start_matches("mailto:")
                .to_owned(),
        }
    }
}
fn choices(c: &Config, role: &str, offer: &Offer) -> Vec<Value> {
    let offline = c.agent.local_only;
    if role == WEB && offline {
        return vec![];
    }
    let current = c.roles.get(role).map(|r| r.server.as_str());
    let mut out = vec![];
    for (name, server) in &c.tool_servers {
        if !server.enabled
            || !server.read_only
            || (offline && !server.url.is_empty() && !loopback(&server.url))
        {
            continue;
        }
        let selected = current == Some(name);
        let relevant = server
            .tools
            .iter()
            .flatten()
            .any(|n| mcp::role_for(n) == Some(role))
            || mcp::role_for(name) == Some(role)
            || server.args.first().is_some_and(|cmd| {
                cmd == if role == FILES {
                    "file-index-serve"
                } else {
                    "web-search-serve"
                }
            });
        if !selected && !relevant {
            continue;
        }
        let item = pick(
            &format!("connected:{name}"),
            &name.replace('_', " "),
            if selected {
                "Your current search source."
            } else {
                "Already connected to Happy Bot."
            },
            if role == FILES {
                "File searches send the words you type to this index."
            } else {
                "Search terms go to this server and its search providers."
            },
        );
        if selected {
            out.insert(0, item)
        } else {
            out.push(item)
        }
    }
    if role == FILES {
        for (index, _, title, detail) in INDEXES {
            if !Backend::index(index).is_some_and(files::index_ready) {
                continue;
            }
            out.push(pick(
                &format!("builtin:{index}"),
                title,
                detail,
                "Search stays on this computer.",
            ));
        }
    } else {
        // The recommended web search: a private SearXNG Happy Bot installs and updates.
        let mut mine = pick(
            "builtin:searxng",
            if offer.installed {
                "Your SearXNG, set up by Happy Bot"
            } else {
                "Set up SearXNG for me"
            },
            &format!(
                "SearXNG asks several search engines at once (such as Google, Bing and DuckDuckGo) and merges what they find. Happy Bot runs its own private copy on this computer and keeps it updated. {}",
                if offer.installed {
                    "It is already installed."
                } else {
                    offer.download
                }
            ),
            "Your web questions go from this computer straight to the search engines SearXNG asks, without your accounts or cookies. No one search company sees them all. A contact, if you add one, is sent to Wikipedia and OpenStreetMap with searches.",
        );
        mine["ready"] = (offer.installed || offer.ready).into();
        mine["inputs"] = json!([{"name":"SEARXNG_CONTACT","label":"Contact (optional)","secret":false,"optional":true,
            "value":offer.contact,"help_url":"",
            "help":"Only needed for results from Wikipedia and OpenStreetMap: their rules ask anyone running a search service for a way to reach them. Enter an email address or web page and it is sent to them with your searches. Leave it empty to search without them; the other search engines still work."}]);
        if !(offer.installed || offer.ready) {
            mine["problem"] = "Needs Podman or Docker, or the uv installer. Install one from your software manager, then check again.".into();
        }
        out.push(mine);
        let mut searx = pick(
            "suggested:searxng",
            "Your own SearXNG",
            "Use an existing SearXNG service with JSON search enabled.",
            "Searches go to the engines configured in your SearXNG.",
        );
        searx["inputs"] = json!([{"name":"SEARXNG_URL","label":"SearXNG address","secret":false,"value":"","help_url":"https://docs.searxng.org/"}]);
        out.push(searx);
        out.push(pick(
            "suggested:purili",
            "Purili",
            "Search the independent index at puri.li without an account.",
            "Every web query goes to Purili.",
        ));
        for (id, title, program, key, help) in [
            ("duckduckgo", "DuckDuckGo", "uvx", "", ""),
            (
                "brave",
                "Brave Search",
                "npx",
                "BRAVE_API_KEY",
                "https://brave.com/search/api/",
            ),
            (
                "tavily",
                "Tavily",
                "npx",
                "TAVILY_API_KEY",
                "https://tavily.com/",
            ),
        ] {
            let mut option = pick(
                &format!("suggested:{id}"),
                title,
                &format!(
                    "Test the {title} search tool. The first run downloads its package using {program}."
                ),
                &format!("Web queries go to {title}."),
            );
            if files::program(program).is_none() {
                option["ready"] = false.into();
                option["problem"] = json!(format!("Install {program} first."));
            }
            if !key.is_empty() {
                option["inputs"] = json!([{"name":key,"label":format!("{title} API key"),"secret":true,"value":"","help_url":help}]);
            }
            out.push(option);
        }
    }
    for found in discovery::find() {
        let name = found.public["name"].as_str().unwrap_or_default();
        if c.tool_servers.values().any(|entry| {
            found.entry["command"] == entry.command && found.entry["args"] == json!(entry.args)
        }) {
            continue;
        }
        let launch = found.public["launch_id"].as_str().unwrap_or_default();
        let command = found.public["command"].as_str().unwrap_or_default();
        let mut option = pick(
            &format!("found:{launch}"),
            name,
            &format!(
                "Found in {}. Choosing this starts {command} to test search.",
                found.public["source"].as_str().unwrap_or_default()
            ),
            "This server receives search terms and can read files. Use only commands you trust.",
        );
        option["guided"] = (mcp::role_for(name) == Some(role)).into();
        out.push(option);
    }
    if let Some(top) = out.iter_mut().find(|row| {
        row["ready"] == true
            && row["guided"] != false
            && row["inputs"]
                .as_array()
                .is_some_and(|inputs| inputs.is_empty())
    }) {
        top["recommended"] = true.into()
    }
    out
}
fn changed() -> Fault {
    Fault::new(
        "changed",
        "The settings changed. Review the search source and try again.",
    )
}
fn role_for(tool: &str, args: Value) -> Value {
    json!({"tool":tool,"query_argument":"query","arguments":args})
}
async fn proposal(server: &ToolServer, offline: bool, name: &str, job: &str) -> Result {
    let mut found = mcp::list(server, offline)
        .await?
        .into_iter()
        .filter_map(|t| mcp::describe(name, &t).1)
        .filter(|p| p["role"] == job)
        .map(|p| p["config"].clone())
        .collect::<Vec<_>>();
    found.sort_by_key(|p| p["tool"] != "machine_context_search");
    found.into_iter().next().ok_or_else(|| {
        Fault::invalid("No matching search tool was found. Check the server's tool list.")
    })
}
fn suggested(id: &str, inputs: &Value) -> Result<(String, Value, Value)> {
    let field = |key: &str| inputs[key].as_str().unwrap_or_default().trim();
    let (cmd, args, tool, key, limit) = match id {
        "suggested:searxng" => {
            let address = field("SEARXNG_URL").trim_end_matches('/').to_string();
            let url = network::endpoint(&address)?;
            if url.query().is_some() {
                return Err(Fault::invalid(
                    "Enter the base address without search parameters.",
                ));
            }
            return Ok((
                "my_searxng".into(),
                built_in("web-search-serve", &address),
                role_for("search", json!({"limit":8})),
            ));
        }
        "suggested:purili" => {
            return Ok((
                "purili".into(),
                json!({"url":"https://puri.li/mcp","enabled":true,"read_only":true,"tools":["web_search"]}),
                role_for("web_search", json!({})),
            ));
        }
        "suggested:duckduckgo" => (
            "uvx",
            json!(["duckduckgo-mcp-server@0.7.0"]),
            "search",
            "",
            "max_results",
        ),
        "suggested:brave" => (
            "npx",
            json!(["-y", "@brave/brave-search-mcp-server@2.2.0"]),
            "brave_web_search",
            "BRAVE_API_KEY",
            "count",
        ),
        "suggested:tavily" => (
            "npx",
            json!(["-y", "tavily-mcp@0.2.22"]),
            "tavily_search",
            "TAVILY_API_KEY",
            "max_results",
        ),
        _ => return Err(Fault::invalid("Choose a listed web source.")),
    };
    if files::program(cmd).is_none() {
        return Err(Fault::invalid(format!("Install {cmd} first.")));
    }
    let mut env = json!({});
    if !key.is_empty() {
        if field(key).is_empty() {
            return Err(Fault::invalid("An API key is required."));
        }
        env[key] = json!(field(key));
    }
    Ok((
        id.trim_start_matches("suggested:").into(),
        json!({"command":cmd,"args":args,"env":env,"tools":[tool],"read_only":true}),
        role_for(tool, json!({(limit):8})),
    ))
}
async fn choose(
    s: &Arc<Session>,
    c: &Config,
    role: &str,
    id: &str,
    inputs: &Value,
) -> Result<(String, Option<Value>, Value)> {
    let offline = c.agent.local_only;
    if offline && role == WEB {
        return Err(Fault::denied("Local Only blocks web search."));
    }
    if let Some(name) = id.strip_prefix("connected:") {
        let entry = c
            .tool_servers
            .get(name)
            .filter(|v| v.enabled && v.read_only)
            .ok_or_else(changed)?;
        let config = if let Some(current) = c.roles.get(role).filter(|v| v.server == name) {
            json!(current)
        } else {
            proposal(entry, offline, name, role).await?
        };
        return Ok((name.into(), None, config));
    }
    let (wanted, entry, config) = if let Some(id) = id.strip_prefix("found:") {
        let id = id.to_string();
        let found = api::blocking(move || {
            discovery::find()
                .into_iter()
                .find(|item| item.public["launch_id"] == id)
                .ok_or_else(changed)
        })
        .await?;
        let name = found.public["name"]
            .as_str()
            .ok_or_else(changed)?
            .to_string();
        let mut entry = found.entry;
        entry["read_only"] = true.into();
        let server = serde_json::from_value(entry.clone()).map_err(|_| changed())?;
        let config = proposal(&server, offline, &name, role).await?;
        entry["tools"] = json!([config["tool"]]);
        (name, entry, config)
    } else if id == "builtin:searxng" {
        if role != WEB {
            return Err(Fault::invalid("Choose a listed web source for web search."));
        }
        let contact = inputs["SEARXNG_CONTACT"].as_str().unwrap_or_default();
        let address = searxng::set_up(s, Some(contact)).await?;
        (
            "searxng".to_string(),
            built_in("web-search-serve", &address),
            role_for("search", json!({"limit":8})),
        )
    } else if role == FILES {
        let &(index, name, _, _) = INDEXES
            .iter()
            .find(|(i, _, _, _)| id.strip_prefix("builtin:") == Some(*i))
            .ok_or_else(|| Fault::invalid("Choose a listed file index."))?;
        (
            name.to_string(),
            built_in("file-index-serve", index),
            role_for("find_files", json!({"limit":8})),
        )
    } else {
        suggested(id, inputs)?
    };
    let mut name = wanted.clone();
    for suffix in 2.. {
        let Some(server) = c.tool_servers.get(&name) else {
            break;
        };
        let expected: ToolServer = serde_json::from_value(entry.clone()).map_err(|_| changed())?;
        if server.env == expected.env
            && server.headers == expected.headers
            && json!(server) == json!(expected)
        {
            return Ok((name, None, config));
        }
        name = format!("{wanted}_{suffix}");
    }
    Ok((name, Some(entry), config))
}
pub(in crate::session) async fn route(s: Arc<Session>, r: &Input) -> Result {
    let role = match r.arg("role") {
        FILES => FILES,
        WEB => WEB,
        _ => return Err(Fault::invalid("Choose file or web search.")),
    };
    let old = s.settings();
    if r.path == "/search/choices" {
        let offer = Offer::read().await;
        return api::blocking(move || {
            Ok(json!({"ok":true,"choices":choices(&old.value,role,&offer)}))
        })
        .await;
    }
    let (name, entry, mut config) =
        choose(&s, &old.value, role, r.arg("choice"), &r.body["inputs"]).await?;
    config["server"] = json!(name);
    let update = |doc: &mut Value| {
        if let Some(entry) = &entry {
            doc["tool_servers"][&name] = entry.clone();
        }
        doc["roles"][role] = config.clone();
    };
    let mut candidate = preferences::private_snapshot(&old.value);
    update(&mut candidate);
    let checked = Settings::parse(candidate.to_string().as_bytes(), &platform::home())
        .map_err(Fault::invalid)?;
    if role == FILES {
        tokio::time::timeout(
            Duration::from_secs(60),
            super::find(&s, &checked.value, "document".to_string(), 8),
        )
        .await
        .map_err(|_| super::TIMEOUT)??;
    } else if super::web_from(&s, &checked.value, "weather", 8)
        .await?
        .is_empty()
    {
        return Err(Fault::failed(
            "The search returned no web pages. Try another source.",
        ));
    }
    let saved = s.profile().change(|doc| {
        if !Arc::ptr_eq(&old, &s.settings()) {
            return Err(changed());
        }
        update(doc);
        Ok(())
    })?;
    Ok(
        json!({"ok":true,"server":name,"settings":saved.value,"message":"The test search succeeded."}),
    )
}
