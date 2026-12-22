//! Reads and operates other applications' interfaces through AT-SPI, the
//! accessibility bus screen readers use, for the GUI and browser tools.
//!
//! `connect` asks the session's `org.a11y.Bus` for the accessibility bus
//! address, turns on `org.a11y.Status.IsEnabled` so applications publish
//! their trees and opens a separate connection to that bus. The connection is
//! cached and dropped after a failed call, so the next request rediscovers a
//! restarted bus instead of failing until the daemon restarts. Unlike the
//! reference, Happy Bot never restarts the user's `at-spi-dbus-bus.service`.
//!
//! A `Snapshot` is one reading of one window: an ordered list of `Element`s
//! with refs such as `e12`, valid only for that snapshot. The last
//! `KEPT_SNAPSHOTS` are kept so a following action resolves a ref against
//! the exact tree that was shown. Actions re-check that the element is still
//! alive (`ElementGone` maps to a fault telling the model to snapshot again).
//! Password fields never expose their text. Every call is an async D-Bus round
//! trip bounded by `CALL_TIMEOUT`; an action that opens a modal dialog may not
//! answer in time and is reported as sent. This file owns the connection,
//! types and per-node reads; `atspi/snapshot.rs` finds windows and reads
//! snapshots, `atspi/menus.rs` lists a window's menu commands,
//! `atspi/actions.rs` acts on elements and `atspi/web.rs` reads web pages.
mod actions;
mod menus;
mod snapshot;
mod web;
pub(super) use actions::{get_text, grab_focus, press, set_text};
pub(super) use menus::{MenuCommand, checked, menu_commands};
pub(super) use snapshot::{find_elements, find_window, last_snapshot, take_snapshot};
pub(super) use web::{focus_page_field, focused_page_field, page_fields, page_text};

use super::{api::Fault, bus};
use std::{
    collections::VecDeque,
    sync::Mutex,
    time::{Duration, Instant},
};
use zbus::{Connection, zvariant::OwnedObjectPath, zvariant::OwnedValue};

pub(super) const MAX_NODES: usize = 6000;
pub(super) const MAX_DEPTH: usize = 40;
pub(super) const MAX_CHILDREN: usize = 400;
const VALUE_CHARS: usize = 80;
const KEPT_SNAPSHOTS: usize = 16;
const CALL_TIMEOUT: Duration = Duration::from_millis(2500);
const REGISTER_WAIT: Duration = Duration::from_secs(3);
const INTERACTIVE: &[&str] = &[
    "push button",
    "button",
    "toggle button",
    "check box",
    "radio button",
    "menu item",
    "check menu item",
    "radio menu item",
    "menu",
    "combo box",
    "entry",
    "text",
    "password text",
    "spin button",
    "slider",
    "page tab",
    "link",
    "list item",
    "tree item",
    "table cell",
    "push button menu",
    "document text",
    "terminal",
    "paragraph",
];
const READABLE: &[&str] = &[
    "label",
    "heading",
    "static",
    "alert",
    "status bar",
    "notification",
    "tool tip",
];
const TEXT_ROLES: &[&str] = &[
    "entry",
    "text",
    "document text",
    "paragraph",
    "terminal",
    "progress bar",
];
// AT-SPI StateType bit numbers.
const ACTIVE: u32 = 1;
const CHECKED: u32 = 4;
const DEFUNCT: u32 = 6;
const EDITABLE: u32 = 7;
const ENABLED: u32 = 8;
const EXPANDED: u32 = 10;
const FOCUSED: u32 = 12;
const SELECTED: u32 = 23;
const SENSITIVE: u32 = 24;
const SHOWING: u32 = 25;
const INDETERMINATE: u32 = 32;
const LABELLED_BY: u32 = 2;
const ACCESSIBLE: &str = "org.a11y.atspi.Accessible";

/// Why an accessibility call failed.
pub(super) enum Error {
    /// The element left the interface; the model must take a new snapshot.
    Gone,
    /// AT-SPI cannot be used, or the application refused; the text says why.
    Unavailable(String),
}
pub(super) type Outcome<T> = std::result::Result<T, Error>;
impl From<Error> for Fault {
    fn from(e: Error) -> Self {
        match e {
            Error::Gone => Fault::failed("the element is no longer part of the window"),
            Error::Unavailable(m) => Fault::failed(m),
        }
    }
}
fn unavailable(m: impl Into<String>) -> Error {
    Error::Unavailable(m.into())
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub(super) struct Node {
    pub bus: String,
    pub path: OwnedObjectPath,
}
#[derive(Clone, Debug)]
pub(super) struct Element {
    pub reference: String,
    pub role: String,
    pub name: String,
    pub depth: usize,
    pub showing: bool,
    pub states: Vec<&'static str>,
    pub actions: Vec<String>,
    pub editable: bool,
    pub value: String,
    pub in_page: bool,
    pub node: Node,
}
#[derive(Clone, Debug)]
pub(super) struct Snapshot {
    pub pid: i64,
    pub title: String,
    pub application: String,
    pub elements: Vec<Element>,
    pub truncated: bool,
    pub window_id: String,
}
impl Snapshot {
    pub(super) fn by_ref(&self, reference: &str) -> Option<&Element> {
        self.elements.iter().find(|e| e.reference == reference)
    }
}
/// The reference's `!r`: Python's repr of a string.
fn repr(text: &str) -> String {
    let quote = if text.contains('\'') && !text.contains('"') {
        '"'
    } else {
        '\''
    };
    let mut out = String::from(quote);
    for c in text.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            '\r' => out.push_str("\\r"),
            c if c == quote => {
                out.push('\\');
                out.push(c)
            }
            c => out.push(c),
        }
    }
    out.push(quote);
    out
}
impl Element {
    pub(super) fn line(&self) -> String {
        let mut parts = vec![format!("{} {}", self.reference, self.role)];
        if !self.name.is_empty() {
            parts.push(format!("\"{}\"", self.name));
        }
        let preview = cut(&self.name, VALUE_CHARS);
        let cleaned = clean(&self.value);
        if !self.value.is_empty() && cleaned != self.name && cleaned != preview {
            parts.push(format!("= {}", repr(&self.value)));
        }
        let mut flags: Vec<&str> = self.states.clone();
        if self.editable {
            flags.push("editable")
        }
        if !self.showing {
            flags.push("hidden")
        }
        if !flags.is_empty() {
            parts.push(format!("[{}]", flags.join(", ")));
        }
        format!("{}{}", "  ".repeat(self.depth.min(6)), parts.join(" "))
    }
}
fn cut(text: &str, limit: usize) -> String {
    if text.chars().count() > limit {
        text.chars().take(limit).collect::<String>() + "…"
    } else {
        text.to_owned()
    }
}
pub(super) fn clean(text: &str) -> String {
    text.replace('&', "")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

static BUS: tokio::sync::Mutex<Option<(Connection, Instant)>> = tokio::sync::Mutex::const_new(None);
static SNAPSHOTS: Mutex<VecDeque<Snapshot>> = Mutex::new(VecDeque::new());

/// The accessibility bus, with the enabled flag on and the time it was turned on.
pub(super) async fn connect() -> Outcome<(Connection, Instant)> {
    let mut cached = BUS.lock().await;
    if let Some(found) = cached.as_ref() {
        return Ok(found.clone());
    }
    let launcher = bus::proxy("org.a11y.Bus", "/org/a11y/bus", "org.a11y.Bus")
        .await
        .map_err(|_| unavailable("could not access the desktop session bus"))?;
    let address: String = launcher.call("GetAddress", &()).await.map_err(|e| {
        unavailable(format!(
            "desktop accessibility bus discovery or connection failed: {e}"
        ))
    })?;
    let status = bus::proxy(
        "org.a11y.Bus",
        "/org/a11y/bus",
        "org.freedesktop.DBus.Properties",
    )
    .await
    .map_err(|_| unavailable("could not access the desktop session bus"))?;
    status
        .call::<_, _, ()>(
            "Set",
            &(
                "org.a11y.Status",
                "IsEnabled",
                zbus::zvariant::Value::from(true),
            ),
        )
        .await
        .map_err(|e| unavailable(format!("could not turn on desktop accessibility: {e}")))?;
    let connection = zbus::connection::Builder::address(address.as_str())
        .map(|b| b.method_timeout(CALL_TIMEOUT))
        .map_err(|e| {
            unavailable(format!(
                "desktop accessibility bus discovery or connection failed: {e}"
            ))
        })?
        .build()
        .await
        .map_err(|e| {
            unavailable(format!(
                "desktop accessibility bus discovery or connection failed: {e}"
            ))
        })?;
    *cached = Some((connection, Instant::now()));
    Ok(cached.clone().unwrap())
}
/// Forget the connection after a transport failure so the next call reconnects.
async fn reset() {
    *BUS.lock().await = None;
}

pub(super) async fn call<B, R>(
    c: &Connection,
    node: &Node,
    iface: &str,
    method: &str,
    body: &B,
) -> zbus::Result<R>
where
    B: serde::Serialize + zbus::zvariant::DynamicType,
    R: for<'d> zbus::zvariant::DynamicDeserialize<'d>,
{
    c.call_method(
        Some(node.bus.as_str()),
        node.path.as_str(),
        Some(iface),
        method,
        body,
    )
    .await?
    .body()
    .deserialize::<R>()
}
pub(super) async fn property<T: TryFrom<OwnedValue>>(
    c: &Connection,
    node: &Node,
    iface: &str,
    name: &str,
) -> Option<T> {
    let v: OwnedValue = call(
        c,
        node,
        "org.freedesktop.DBus.Properties",
        "Get",
        &(iface, name),
    )
    .await
    .ok()?;
    T::try_from(v).ok()
}
pub(super) async fn role(c: &Connection, node: &Node) -> zbus::Result<String> {
    call(c, node, ACCESSIBLE, "GetRoleName", &()).await
}
pub(super) async fn name(c: &Connection, node: &Node) -> String {
    clean(
        &property::<String>(c, node, ACCESSIBLE, "Name")
            .await
            .unwrap_or_default(),
    )
}
pub(super) async fn states(c: &Connection, node: &Node) -> u64 {
    let bits: Vec<u32> = call(c, node, ACCESSIBLE, "GetState", &())
        .await
        .unwrap_or_default();
    bits.iter()
        .take(2)
        .enumerate()
        .fold(0, |acc, (i, b)| acc | (u64::from(*b) << (32 * i)))
}
pub(super) fn has(state: u64, bit: u32) -> bool {
    state & (1 << bit) != 0
}
pub(super) async fn children(c: &Connection, node: &Node) -> Vec<Node> {
    let found: Vec<(String, OwnedObjectPath)> = call(c, node, ACCESSIBLE, "GetChildren", &())
        .await
        .unwrap_or_default();
    found
        .into_iter()
        .map(|(bus, path)| Node { bus, path })
        .filter(|n| n.path.as_str() != "/org/a11y/atspi/null")
        .collect()
}
async fn interfaces(c: &Connection, node: &Node) -> Vec<String> {
    call(c, node, ACCESSIBLE, "GetInterfaces", &())
        .await
        .unwrap_or_default()
}
fn implements(list: &[String], name: &str) -> bool {
    list.iter().any(|i| i == &format!("org.a11y.atspi.{name}"))
}
/// A name for an unnamed element: the label that points at it, else its description.
pub(super) async fn label_of(c: &Connection, node: &Node) -> String {
    let relations: Vec<(u32, Vec<(String, OwnedObjectPath)>)> =
        call(c, node, ACCESSIBLE, "GetRelationSet", &())
            .await
            .unwrap_or_default();
    for (kind, targets) in relations {
        if kind == LABELLED_BY
            && let Some((bus, path)) = targets.into_iter().next()
        {
            let label = name(c, &Node { bus, path }).await;
            if !label.is_empty() {
                return label;
            }
        }
    }
    clean(
        &property::<String>(c, node, ACCESSIBLE, "Description")
            .await
            .unwrap_or_default(),
    )
}
/// `(first limit characters, total length)` of a node's text.
pub(super) async fn read_text(
    c: &Connection,
    node: &Node,
    limit: usize,
) -> zbus::Result<(String, usize)> {
    let count = property::<i32>(c, node, "org.a11y.atspi.Text", "CharacterCount")
        .await
        .unwrap_or(0)
        .max(0) as usize;
    let end = count.min(limit) as i32;
    let text: String = call(c, node, "org.a11y.atspi.Text", "GetText", &(0i32, end)).await?;
    Ok((text, count))
}
async fn progress(c: &Connection, node: &Node, state: u64, ifaces: &[String]) -> String {
    if has(state, INDETERMINATE) {
        return "indeterminate".into();
    }
    if !implements(ifaces, "Value") {
        return String::new();
    }
    let iface = "org.a11y.atspi.Value";
    if let Some(text) = property::<String>(c, node, iface, "Text").await {
        let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
        if !text.is_empty() {
            return cut(&text, VALUE_CHARS);
        }
    }
    let low = property::<f64>(c, node, iface, "MinimumValue")
        .await
        .unwrap_or(0.0);
    let high = property::<f64>(c, node, iface, "MaximumValue")
        .await
        .unwrap_or(0.0);
    if high == low {
        return "indeterminate".into();
    }
    let current = property::<f64>(c, node, iface, "CurrentValue")
        .await
        .unwrap_or(0.0);
    let span = high - low;
    if span.is_finite() && (low..=high).contains(&current) {
        let percent = format!("{:.1}", 100.0 * (current - low) / span);
        return format!("{}%", percent.strip_suffix(".0").unwrap_or(&percent));
    }
    String::new()
}
pub(super) async fn value_of(
    c: &Connection,
    node: &Node,
    editable: bool,
    role: &str,
    state: u64,
    ifaces: &[String],
) -> String {
    if role == "password text" {
        return String::new();
    }
    if role == "progress bar" {
        let v = progress(c, node, state, ifaces).await;
        if !v.is_empty() {
            return v;
        }
    }
    if (editable || TEXT_ROLES.contains(&role) || READABLE.contains(&role))
        && implements(ifaces, "Text")
        && let Ok((content, count)) = read_text(c, node, VALUE_CHARS).await
    {
        let joined = content.split_whitespace().collect::<Vec<_>>().join(" ");
        return if count > VALUE_CHARS {
            joined + "…"
        } else {
            joined
        };
    }
    String::new()
}
#[cfg(test)]
pub(super) use tests::sample;
#[cfg(test)]
pub(super) mod tests {
    use super::*;
    pub(super) fn element(name: &str, showing: bool, actions: bool) -> Element {
        Element {
            reference: "e1".into(),
            role: "push button".into(),
            name: name.into(),
            depth: 1,
            showing,
            states: vec![],
            actions: if actions {
                vec!["press".into()]
            } else {
                vec![]
            },
            editable: false,
            value: String::new(),
            in_page: false,
            node: Node {
                bus: ":1.1".into(),
                path: OwnedObjectPath::try_from("/a").unwrap(),
            },
        }
    }
    pub(in super::super) fn sample(name: &str) -> Element {
        element(name, false, true)
    }
    #[test]
    fn lines_and_repr_match_python() {
        let mut e = element("Save", true, true);
        e.value = "it's".into();
        e.states = vec!["focused"];
        assert_eq!(e.line(), "  e1 push button \"Save\" = \"it's\" [focused]");
        assert_eq!(repr("a\nb"), "'a\\nb'");
        assert_eq!(clean(" &Save  as "), "Save as");
    }
}
