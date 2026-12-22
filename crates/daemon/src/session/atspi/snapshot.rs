//! Finds a process's accessible window and reads it into a `Snapshot`.
//!
//! `find_window` lists the applications registered by a process (matched by
//! the accessibility bus's `GetConnectionUnixProcessID`) and picks the window
//! by exact title; a targeted read refuses ambiguous siblings, and only an
//! untargeted read falls back to the active or last window. Right after the
//! enabled flag is turned on, applications get `REGISTER_WAIT` to register.
//! `take_snapshot` walks at most `MAX_NODES` nodes, `MAX_DEPTH` levels and
//! `MAX_CHILDREN` children per node, records whether each element lies inside
//! a web page, and keeps the last `KEPT_SNAPSHOTS` for ref resolution.
//! `find_elements` matches labels exactly, then by prefix, then by substring.
use super::*;

async fn pid_of(c: &Connection, bus: &str) -> Option<i64> {
    let dbus = Node {
        bus: "org.freedesktop.DBus".into(),
        path: OwnedObjectPath::try_from("/org/freedesktop/DBus").ok()?,
    };
    call::<_, u32>(
        c,
        &dbus,
        "org.freedesktop.DBus",
        "GetConnectionUnixProcessID",
        &(bus,),
    )
    .await
    .ok()
    .map(i64::from)
}
/// `(application, window)` pairs registered by process `pid`.
async fn windows_of(c: &Connection, pid: i64) -> Vec<(Node, Node)> {
    let root = Node {
        bus: "org.a11y.atspi.Registry".into(),
        path: OwnedObjectPath::try_from("/org/a11y/atspi/accessible/root").unwrap(),
    };
    let apps: Vec<(String, OwnedObjectPath)> =
        match call(c, &root, ACCESSIBLE, "GetChildren", &()).await {
            Ok(apps) => apps,
            Err(_) => {
                reset().await;
                return vec![];
            }
        };
    let mut found = vec![];
    for app in apps.into_iter().map(|(bus, path)| Node { bus, path }) {
        if pid_of(c, &app.bus).await == Some(pid) {
            for window in children(c, &app).await {
                found.push((app.clone(), window));
            }
        }
    }
    found
}
/// The window of `pid` named `title`; an untargeted read may fall back to the active one.
pub(in super::super) async fn find_window(
    pid: i64,
    title: &str,
    require_title: bool,
) -> Outcome<(Connection, Node, Node)> {
    let (c, enabled) = connect().await?;
    let mut candidates = windows_of(&c, pid).await;
    while candidates.is_empty() && enabled.elapsed() < REGISTER_WAIT {
        tokio::time::sleep(Duration::from_millis(200)).await;
        candidates = windows_of(&c, pid).await;
    }
    if candidates.is_empty() {
        return Err(unavailable(
            "this application does not publish its interface for assistive tools, so it cannot be operated this way",
        ));
    }
    let wanted = clean(title);
    if require_title {
        let caption = wanted.to_lowercase();
        let mut named = vec![];
        for (app, window) in &candidates {
            named.push((
                app.clone(),
                window.clone(),
                name(&c, window).await.to_lowercase(),
                name(&c, app).await.to_lowercase(),
            ));
        }
        let mut matches: Vec<_> = named
            .iter()
            .filter(|n| !n.2.is_empty() && n.2 == caption)
            .collect();
        if matches.is_empty() {
            matches = named
                .iter()
                .filter(|(_, _, title, app)| {
                    !title.is_empty()
                        && !app.is_empty()
                        && [app.as_str(), app.rsplit('.').next().unwrap_or(app)]
                            .iter()
                            .any(|suffix| {
                                [" — ", " – ", " - "]
                                    .iter()
                                    .any(|sep| caption == format!("{title}{sep}{suffix}"))
                            })
                })
                .collect();
        }
        if let [(app, window, _, _)] = matches.as_slice() {
            return Ok((c, app.clone(), window.clone()));
        }
        return Err(unavailable(format!(
            "The application does not expose a unique accessible window matching \"{title}\"."
        )));
    }
    for (app, window) in &candidates {
        if name(&c, window).await == wanted {
            return Ok((c.clone(), app.clone(), window.clone()));
        }
    }
    for (app, window) in &candidates {
        if has(states(&c, window).await, ACTIVE) {
            return Ok((c.clone(), app.clone(), window.clone()));
        }
    }
    let (app, window) = candidates.pop().unwrap();
    Ok((c, app, window))
}
/// Read the window's controls into a new snapshot and keep it for later actions.
pub(in super::super) async fn take_snapshot(
    pid: i64,
    title: &str,
    window_id: &str,
    require_title: bool,
) -> Outcome<Snapshot> {
    let (c, app, window) = find_window(pid, title, require_title).await?;
    let mut elements = vec![];
    let mut visited = 0;
    let mut truncated = false;
    let mut stack = vec![(window.clone(), 0usize, false)];
    while let Some((node, depth, in_page)) = stack.pop() {
        if visited >= MAX_NODES || depth > MAX_DEPTH {
            truncated = true;
            continue;
        }
        visited += 1;
        let Ok(role) = role(&c, &node).await else {
            continue;
        };
        let mut label = name(&c, &node).await;
        if label.is_empty() {
            label = label_of(&c, &node).await;
        }
        let state = states(&c, &node).await;
        let ifaces = interfaces(&c, &node).await;
        let mut actions = vec![];
        if implements(&ifaces, "Action") {
            let count = property::<i32>(&c, &node, "org.a11y.atspi.Action", "NActions")
                .await
                .unwrap_or(0);
            for i in 0..count.max(0) {
                actions.push(
                    call::<_, String>(&c, &node, "org.a11y.atspi.Action", "GetName", &(i,))
                        .await
                        .unwrap_or_default(),
                );
            }
        }
        let editable = has(state, EDITABLE);
        let showing = has(state, SHOWING);
        let interactive = editable
            || INTERACTIVE.contains(&role.as_str()) && (!label.is_empty() || !actions.is_empty());
        let context = READABLE.contains(&role.as_str())
            || matches!(role.as_str(), "dialog" | "frame" | "progress bar");
        if interactive || showing && context {
            let value = value_of(&c, &node, editable, &role, state, &ifaces).await;
            if interactive || !label.is_empty() || !value.is_empty() || role == "progress bar" {
                let mut flags = vec![];
                for (bit, flag) in [
                    (FOCUSED, "focused"),
                    (CHECKED, "checked"),
                    (SELECTED, "selected"),
                    (EXPANDED, "expanded"),
                ] {
                    if has(state, bit) {
                        flags.push(flag)
                    }
                }
                if !has(state, ENABLED) && !has(state, SENSITIVE) {
                    flags.push("disabled")
                }
                elements.push(Element {
                    reference: format!("e{}", elements.len() + 1),
                    role: role.clone(),
                    name: label,
                    depth,
                    showing,
                    states: flags,
                    actions,
                    editable: editable || implements(&ifaces, "EditableText"),
                    value,
                    in_page,
                    node: node.clone(),
                });
            }
        }
        let kids = children(&c, &node).await;
        if kids.len() > MAX_CHILDREN {
            truncated = true;
        }
        let inside = in_page || role == "document web";
        for child in kids.into_iter().take(MAX_CHILDREN).rev() {
            stack.push((child, depth + 1, inside));
        }
    }
    let snapshot = Snapshot {
        pid,
        title: name(&c, &window).await,
        application: name(&c, &app).await,
        elements,
        truncated,
        window_id: window_id.into(),
    };
    if let Ok(mut kept) = SNAPSHOTS.lock() {
        kept.push_back(snapshot.clone());
        while kept.len() > KEPT_SNAPSHOTS {
            kept.pop_front();
        }
    }
    Ok(snapshot)
}
/// The latest snapshot taken of a window of process `pid`.
pub(in super::super) fn last_snapshot(pid: i64) -> Option<Snapshot> {
    SNAPSHOTS
        .lock()
        .ok()?
        .iter()
        .rev()
        .find(|s| s.pid == pid)
        .cloned()
}
/// Match names (exact, prefix, substring); a read-only query can also match visible roles or values.
pub(in super::super) fn find_elements<'a>(
    s: &'a Snapshot,
    text: &str,
    actionable_only: bool,
    visible_details: bool,
) -> Vec<&'a Element> {
    let wanted = clean(text).to_lowercase();
    let wanted = wanted.trim_end_matches(['.', '…']);
    let pool: Vec<(&Element, String)> = s
        .elements
        .iter()
        .filter(|e| !e.name.is_empty() && (!actionable_only || !e.actions.is_empty() || e.editable))
        .map(|e| {
            (
                e,
                e.name
                    .to_lowercase()
                    .trim_end_matches(['.', '…'])
                    .to_owned(),
            )
        })
        .collect();
    let tests: [&dyn Fn(&str) -> bool; 3] = [&|n| n == wanted, &|n| n.starts_with(wanted), &|n| {
        n.contains(wanted)
    }];
    for test in tests {
        let matches: Vec<&Element> = pool
            .iter()
            .filter(|(_, n)| test(n))
            .map(|(e, _)| *e)
            .collect();
        if !matches.is_empty() {
            let showing: Vec<&Element> = matches.iter().copied().filter(|e| e.showing).collect();
            return if showing.is_empty() { matches } else { showing };
        }
    }
    if visible_details && !actionable_only && !wanted.is_empty() {
        return s
            .elements
            .iter()
            .filter(|e| {
                e.showing
                    && (e.role.to_lowercase().contains(wanted)
                        || clean(&e.value).to_lowercase().contains(wanted))
            })
            .collect();
    }
    vec![]
}

#[cfg(test)]
mod tests {
    use super::super::tests::element;
    use super::*;
    #[test]
    fn matching_prefers_exact_then_visible() {
        let mut s = Snapshot {
            pid: 1,
            title: "t".into(),
            application: "a".into(),
            elements: vec![],
            truncated: false,
            window_id: String::new(),
        };
        s.elements = vec![
            element("Save as…", true, true),
            element("Save", false, true),
            element("Save", true, false),
        ];
        let hits = find_elements(&s, "save", true, false);
        assert_eq!(hits.len(), 1);
        assert!(!hits[0].showing);
        assert_eq!(find_elements(&s, "save", false, false).len(), 1);
        assert_eq!(find_elements(&s, "push", false, true).len(), 2);
        assert!(find_elements(&s, "push", false, false).is_empty());
    }
}
