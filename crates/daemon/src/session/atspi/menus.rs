//! Reads the commands in a window's menu bar without opening a menu.
//!
//! Qt and GTK publish closed menus in the accessibility tree, each entry with
//! its label, whether it is available and an action that runs it. `menu_commands`
//! finds the window's menu bars near the top of its tree and lists every entry
//! that runs something, named by its path ("File", "Export", "PDF…"). It reads
//! at most `MAX_ITEMS` nodes and never runs an action; `actions::press` does.
//! A window without a menu bar (most GNOME, Electron and browser windows)
//! gives an empty list.
use super::*;

const MAX_ITEMS: usize = 4000;
/// How far below the window a menu bar can be, and how many nodes to try.
const BAR_DEPTH: usize = 6;
const BAR_NODES: usize = 400;
const CHECKABLE: u32 = 41;

/// One menu entry that runs something.
#[derive(Clone, Debug)]
pub(in super::super) struct MenuCommand {
    /// The labels from the menu bar down to the entry.
    pub path: Vec<String>,
    pub enabled: bool,
    /// Whether a check or radio entry is on; `None` for an ordinary entry.
    pub checked: Option<bool>,
    pub element: Element,
}
fn on(role: &str, state: u64) -> Option<bool> {
    (matches!(role, "check menu item" | "radio menu item") || has(state, CHECKABLE))
        .then(|| has(state, CHECKED))
}
async fn bars(c: &Connection, window: &Node) -> Vec<Node> {
    let mut found = vec![];
    let mut level = vec![window.clone()];
    let mut tried = 0;
    for _ in 0..BAR_DEPTH {
        let mut below = vec![];
        for node in level {
            tried += 1;
            if tried > BAR_NODES {
                return found;
            }
            match role(c, &node).await.as_deref() {
                Ok("menu bar") => found.push(node),
                // Page contents belong to the site, not the application.
                Ok("document web" | "terminal" | "table" | "tree" | "tree table" | "list")
                | Err(_) => (),
                Ok(_) => below.extend(children(c, &node).await),
            }
        }
        level = below;
    }
    found
}
/// The window's title and its menu commands in menu order, and whether some
/// were left out.
pub(in super::super) async fn menu_commands(
    pid: i64,
    title: &str,
    require_title: bool,
) -> Outcome<(Vec<MenuCommand>, bool)> {
    let (c, _, window) = find_window(pid, title, require_title).await?;
    let mut commands = vec![];
    let mut read = 0;
    for bar in bars(&c, &window).await {
        let mut stack: Vec<(Node, Vec<String>)> = children(&c, &bar)
            .await
            .into_iter()
            .rev()
            .map(|n| (n, vec![]))
            .collect();
        while let Some((node, mut path)) = stack.pop() {
            read += 1;
            if read > MAX_ITEMS || path.len() > 8 {
                return Ok((commands, true));
            }
            let (role, label, below) =
                tokio::join!(role(&c, &node), name(&c, &node), children(&c, &node));
            let Ok(role) = role else { continue };
            if role == "separator" {
                continue;
            }
            // A submenu appears twice: the entry that opens it and the menu itself.
            if !label.is_empty() && path.last() != Some(&label) {
                path.push(label.clone());
            }
            if !below.is_empty() {
                stack.extend(below.into_iter().rev().map(|n| (n, path.clone())));
                continue;
            }
            if label.is_empty() || !role.ends_with("menu item") {
                continue;
            }
            let state = states(&c, &node).await;
            commands.push(MenuCommand {
                enabled: has(state, ENABLED) || has(state, SENSITIVE),
                checked: on(&role, state),
                element: Element {
                    reference: "the command".into(),
                    role,
                    name: label,
                    depth: path.len(),
                    showing: has(state, SHOWING),
                    states: vec![],
                    actions: vec![],
                    editable: false,
                    value: String::new(),
                    in_page: false,
                    node,
                },
                path,
            });
        }
    }
    Ok((commands, false))
}
/// Whether a check or radio entry is on now.
pub(in super::super) async fn checked(e: &Element) -> Option<bool> {
    let (c, _) = connect().await.ok()?;
    on(&e.role, states(&c, &e.node).await)
}
