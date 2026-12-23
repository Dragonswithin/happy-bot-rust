//! Browser tools: list, switch and close tabs, read the showing page and fill
//! a form after approval, on the browser windows KWin lists (`BROWSER_APP`)
//! through the accessibility tree every supported browser publishes, so no
//! extension or remote-debugging port is needed.
//!
//! - `browser_tabs` and `read_page` are private reads: results reach an
//!   online model only when the app-context setting allows (`context.rs`).
//! - `switch_tab` presses the matching tab and focuses its window; `close_tabs`
//!   presses each tab's close button, more than one only with `all_matching`,
//!   re-reading the tab strip after each close.
//! - `fill_form` is always `danger`: the approval card lists every field and
//!   its text. It focuses each field by label (`atspi::focus_page_field`),
//!   selects its contents and types through the consented portal (`typing`).
//!   Password fields are never filled and nothing is submitted.
//!
//! Calls are bounded by KWin, AT-SPI and portal timeouts; a browser that
//! changed meanwhile reports that the tabs must be listed again.
use super::super::{
    api::{Fault, Result},
    atspi::{self, Element, Snapshot},
    typing,
};
use super::{
    gui::is_browser,
    windows::{self, failure, text},
};
use regex::Regex;
use serde_json::Value;
use std::{sync::LazyLock, time::Duration};

pub(super) const NAMES: &[&str] = &[
    "browser_tabs",
    "switch_tab",
    "close_tabs",
    "read_page",
    "fill_form",
];
const PAGE_CHARS: usize = 20000;
const MAX_FIELDS: usize = 30;
const TYPE_SETTLE: Duration = Duration::from_millis(150);
static CLOSE_LABEL: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)^close( tab)?$").unwrap());
static MEMORY_NOTE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r" - Memory usage - [\d.]+ ?[KMGT]?B$").unwrap());

/// Browser windows, the active one last.
async fn browser_windows() -> Result<Vec<Value>> {
    let listed = windows::all(false)
        .await
        .map_err(|e| failure(format!("the windows could not be listed: {}", e.message)))?;
    let mut found: Vec<Value> = listed.into_iter().filter(is_browser).collect();
    found.sort_by_key(|w| w["active"] == true);
    Ok(found)
}
async fn choose(a: &Value) -> Result<Value> {
    let found = browser_windows().await?;
    if found.is_empty() {
        return Err(failure("no web browser window is open"));
    }
    let wanted = text(&a["window"]).trim().to_lowercase();
    if wanted.is_empty() {
        return Ok(found.last().unwrap().clone());
    }
    found
        .iter()
        .rev()
        .find(|w| {
            text(&w["id"]).to_lowercase() == wanted
                || text(&w["title"]).to_lowercase().contains(&wanted)
        })
        .cloned()
        .ok_or_else(|| failure(format!("no browser window matches '{wanted}'")))
}
async fn snapshot(w: &Value) -> Result<Snapshot> {
    Ok(atspi::take_snapshot(
        w["pid"].as_i64().unwrap_or(-1),
        &text(&w["title"]),
        &text(&w["id"]),
        false,
    )
    .await?)
}
/// `(tab, its close button)` for every tab, in order.
fn tabs_of(s: &Snapshot) -> Vec<(Element, Option<Element>)> {
    let e = &s.elements;
    let mut found = vec![];
    for (i, tab) in e.iter().enumerate().filter(|(_, x)| x.role == "page tab") {
        let mut close = None;
        for later in &e[i + 1..] {
            if later.role == "page tab" || later.depth < tab.depth {
                break;
            }
            if matches!(later.role.as_str(), "button" | "push button")
                && CLOSE_LABEL.is_match(&later.name)
            {
                close = Some(later.clone());
                break;
            }
        }
        found.push((tab.clone(), close));
    }
    found
}
fn title(tab: &Element) -> String {
    MEMORY_NOTE.replace(&tab.name, "").into_owned()
}
fn matching(s: &Snapshot, words: &str) -> Result<Vec<(Element, Option<Element>)>> {
    let wanted: Vec<String> = words
        .to_lowercase()
        .split_whitespace()
        .map(str::to_owned)
        .collect();
    if wanted.is_empty() {
        return Err(failure("'title' is required: words from the tab's title"));
    }
    Ok(tabs_of(s)
        .into_iter()
        .filter(|(t, _)| wanted.iter().all(|w| title(t).to_lowercase().contains(w)))
        .collect())
}
async fn press(e: &Element) -> Result<()> {
    match atspi::press(e).await {
        Ok(_) => Ok(()),
        Err(atspi::Error::Gone) => Err(failure(
            "the browser changed meanwhile; list the tabs again",
        )),
        Err(other) => Err(other.into()),
    }
}
async fn browser_tabs() -> Result<String> {
    let found = browser_windows().await?;
    if found.is_empty() {
        return Ok("No web browser window is open.".into());
    }
    let mut lines = vec![];
    for w in found.iter().rev() {
        let tabs = tabs_of(&snapshot(w).await?);
        lines.push(format!(
            "{} window (id {}): {} tab{}",
            text(&w["app"]),
            text(&w["id"]),
            tabs.len(),
            if tabs.len() == 1 { "" } else { "s" }
        ));
        lines.extend(tabs.iter().map(|(t, _)| {
            format!(
                "  - {}{}",
                title(t),
                if t.states.contains(&"selected") {
                    " (showing)"
                } else {
                    ""
                }
            )
        }));
    }
    Ok(lines.join("\n"))
}
async fn switch_tab(a: &Value) -> Result<String> {
    let words = text(&a["title"]);
    for w in browser_windows().await?.iter().rev() {
        let matches = matching(&snapshot(w).await?, &words)?;
        if matches.len() > 1 {
            return Err(failure(format!(
                "several tabs match: {}",
                matches
                    .iter()
                    .take(10)
                    .map(|(t, _)| title(t))
                    .collect::<Vec<_>>()
                    .join("; ")
            )));
        }
        if let Some((tab, _)) = matches.first() {
            press(tab).await?;
            windows::focus(&text(&w["id"])).await?;
            return Ok(format!("Switched to the tab \"{}\".", title(tab)));
        }
    }
    Err(failure(format!(
        "no open tab's title contains '{words}'; use browser_tabs to see them"
    )))
}
async fn close_tabs(a: &Value) -> Result<String> {
    let words = text(&a["title"]);
    let every = a["all_matching"] == true;
    let mut closed: Vec<String> = vec![];
    for w in browser_windows().await?.iter().rev() {
        let mut matches = matching(&snapshot(w).await?, &words)?;
        if matches.len() > 1 && !every {
            return Err(failure(format!(
                "{} tabs match; pass all_matching to close them all: {}",
                matches.len(),
                matches
                    .iter()
                    .take(10)
                    .map(|(t, _)| title(t))
                    .collect::<Vec<_>>()
                    .join("; ")
            )));
        }
        while let Some((tab, close)) = matches.first().cloned() {
            let Some(close) = close else {
                return Err(failure(format!(
                    "the tab \"{}\" has no close button to press",
                    title(&tab)
                )));
            };
            press(&close).await?;
            closed.push(title(&tab));
            tokio::time::sleep(Duration::from_millis(300)).await;
            matches = if every {
                matching(&snapshot(w).await?, &words)?
            } else {
                vec![]
            };
            if closed.len() > 100 {
                break;
            }
        }
        if !closed.is_empty() && !every {
            break;
        }
    }
    if closed.is_empty() {
        return Err(failure(format!(
            "no open tab's title contains '{words}'; use browser_tabs to see them"
        )));
    }
    Ok(format!(
        "Closed {} tab{}: {}. The browser's reopen-closed-tab (Ctrl+Shift+T) brings one back.",
        closed.len(),
        if closed.len() == 1 { "" } else { "s" },
        closed.join("; ")
    ))
}
async fn read_page(a: &Value) -> Result<String> {
    let w = choose(a).await?;
    let (pid, wt) = (w["pid"].as_i64().unwrap_or(-1), text(&w["title"]));
    let page = atspi::page_text(pid, &wt, PAGE_CHARS).await?;
    let fields = atspi::page_fields(pid, &wt).await?;
    let url = text(&page["url"]);
    let body = text(&page["text"]);
    let mut lines = vec![
        format!("Page: {}", text(&page["title"])),
        format!(
            "Address: {}",
            if url.is_empty() {
                "unknown".into()
            } else {
                url
            }
        ),
        String::new(),
        if body.is_empty() {
            "(no text)".into()
        } else {
            body
        },
    ];
    if page["truncated"] == true {
        lines.push(format!(
            "[the page is longer; only the first {PAGE_CHARS} characters were read]"
        ));
    }
    if !fields.is_empty() {
        let names: Vec<String> = fields
            .iter()
            .take(MAX_FIELDS)
            .map(|f| {
                let l = text(&f["label"]);
                if l.is_empty() {
                    "(unlabelled)".into()
                } else {
                    l
                }
            })
            .collect();
        let password = fields.iter().any(|f| f["role"] == "password text");
        lines.push(String::new());
        lines.push(format!(
            "Form fields: {}{}",
            names.join(", "),
            if password {
                " (password fields are left to the user)"
            } else {
                ""
            }
        ));
    }
    Ok(lines.join("\n"))
}
fn values(a: &Value) -> Result<Vec<(String, String)>> {
    let Some(map) = a["fields"]
        .as_object()
        .filter(|m| !m.is_empty() && m.len() <= MAX_FIELDS)
    else {
        return Err(failure(format!(
            "'fields' must map 1 to {MAX_FIELDS} field labels to the text for each"
        )));
    };
    Ok(map.iter().map(|(k, v)| (k.clone(), text(v))).collect())
}
async fn fill_form(a: &Value) -> Result<String> {
    let values = values(a)?;
    let w = choose(a).await?;
    windows::focus(&text(&w["id"])).await?;
    tokio::time::sleep(TYPE_SETTLE).await;
    let (pid, wt) = (w["pid"].as_i64().unwrap_or(-1), text(&w["title"]));
    let (mut focused, mut missing, mut ambiguous, mut password) = (vec![], vec![], vec![], vec![]);
    for (label, value) in &values {
        match atspi::focus_page_field(pid, &wt, label).await? {
            "focused" => {
                tokio::time::sleep(TYPE_SETTLE).await;
                typing::press_keys("ctrl+a").await?;
                typing::type_text(value).await?;
                focused.push(label.clone());
            }
            "ambiguous" => ambiguous.push(label.clone()),
            "password" => password.push(label.clone()),
            _ => missing.push(label.clone()),
        }
    }
    let mut parts = vec![if focused.is_empty() {
        "Filled nothing".into()
    } else {
        format!("Filled {}", focused.join(", "))
    }];
    if !missing.is_empty() {
        parts.push(format!("no field called {}", missing.join(", ")));
    }
    if !ambiguous.is_empty() {
        parts.push(format!(
            "several fields match {}; use their full labels",
            ambiguous.join(", ")
        ));
    }
    if !password.is_empty() {
        parts.push(format!(
            "{} is a password field, which is left to the user",
            password.join(", ")
        ));
    }
    Ok(format!(
        "{}. Nothing was sent: the user checks the form and sends it.",
        parts.join("; ")
    ))
}
pub(super) async fn run(name: &str, a: &Value) -> Result<String> {
    match name {
        "browser_tabs" => browser_tabs().await,
        "switch_tab" => switch_tab(a).await,
        "close_tabs" => close_tabs(a).await,
        "read_page" => read_page(a).await,
        "fill_form" => fill_form(a).await,
        _ => Err(Fault::invalid("That tool is unavailable.")),
    }
}
