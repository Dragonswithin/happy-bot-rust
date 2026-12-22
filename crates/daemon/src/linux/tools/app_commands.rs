//! Commands of any open application: list them (`app_commands`) and run one by
//! name (`run_app_command`), the way an application's own AI tools would.
//!
//! Two sources are read together and never open a menu or move the focus: the
//! window's menus (`atspi::menu_commands`), which cover Qt, KDE and GTK
//! applications with a menu bar, and the actions KDE and GTK applications
//! publish on the session bus (`app_bus`), which add toolbar and shortcut
//! actions and applications without a menu bar. An action the menus already
//! show is listed once. A window with neither is reported with the tools that
//! still work on it (`gui`).
//!
//! A command is named by its menu path ("File > Export > PDF…"), its action
//! name, or its label when only one command has it. The application is read
//! again when a command runs, so a name that no longer fits is refused rather
//! than guessed, and one that is switched off is reported as such. `classify`
//! makes a destructive label `danger` before approval, by the same words as a
//! button press, judging the requested name even when it cannot be resolved.
//! Applications confirm receipt, not the effect: the reply reports windows that
//! opened or closed and an on/off command's new state, and otherwise asks the
//! model to check.
use super::super::{
    api::Result,
    app_bus::{self, BusCommand},
    atspi::{self, MenuCommand},
};
use super::{
    gui::{self, PRESS_SETTLE},
    windows::{self, failure, text},
};
use serde_json::Value;

pub(super) const NAMES: &[&str] = &["app_commands", "run_app_command"];
/// A listing longer than this names the remaining menus instead.
const MAX_LIST_CHARS: usize = 7000;
const MAX_CANDIDATES: usize = 12;
const ACTIONS: &str = "Other actions";

#[derive(Clone)]
enum Source {
    Menu(MenuCommand),
    Bus(BusCommand),
}
#[derive(Clone)]
struct Choice {
    /// What to pass to `run_app_command`.
    name: String,
    /// The menu it is in, or `ACTIONS`.
    group: String,
    /// How it reads within its group.
    label: String,
    enabled: bool,
    checked: Option<bool>,
    source: Source,
}
/// Compare labels without case, dots or spacing around `>`.
fn plain(name: &str) -> String {
    name.split('>')
        .map(|part| {
            part.trim()
                .trim_end_matches(['.', '…'])
                .trim_end()
                .to_lowercase()
        })
        .collect::<Vec<_>>()
        .join(" > ")
}
fn from_menu(command: MenuCommand) -> Choice {
    let (label, menus) = command.path.split_last().expect("a menu entry has a label");
    Choice {
        name: command.path.join(" > "),
        group: menus.join(" > "),
        label: label.clone(),
        enabled: command.enabled,
        checked: command.checked,
        source: Source::Menu(command),
    }
}
fn from_bus(command: BusCommand) -> Choice {
    let label = match (command.label.as_str(), command.takes.as_str()) {
        ("", "") => command.id.clone(),
        ("", takes) => format!("{} (needs a value, type {takes})", command.id),
        (label, _) => format!("{} ({label})", command.id),
    };
    Choice {
        name: command.id.clone(),
        group: ACTIONS.into(),
        label,
        enabled: command.enabled,
        checked: command.checked,
        source: Source::Bus(command),
    }
}
fn words(name: &str) -> Vec<String> {
    name.to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(str::to_owned)
        .collect()
}
/// Menu commands first, then the published actions the menus do not show.
fn merged(menus: Vec<MenuCommand>, actions: Vec<BusCommand>) -> Vec<Choice> {
    let mut all: Vec<Choice> = menus.into_iter().map(from_menu).collect();
    let shown: Vec<(String, Vec<String>, Vec<String>)> = all
        .iter()
        .map(|c| (plain(&c.label), words(&c.label), words(&c.name)))
        .collect();
    all.extend(
        actions
            .into_iter()
            .filter(|action| {
                let label = plain(&action.label);
                let id = words(&action.id);
                !shown.iter().any(|(shown, own, path)| {
                    (!label.is_empty() && *shown == label)
                        // KDE names actions after their menu: "file_save_as".
                        || (!own.is_empty()
                            && own.iter().all(|w| id.contains(w))
                            && id.iter().all(|w| path.contains(w)))
                })
            })
            .map(from_bus),
    );
    all
}
async fn read(a: &Value, inspect: bool) -> Result<(Value, Vec<Choice>, bool)> {
    let window = gui::target(a, inspect).await?;
    let selector = a["window"].as_str().unwrap_or_default().trim();
    let (pid, title) = (gui::pid(&window), text(&window["title"]));
    let named = !selector.is_empty() && selector != "current";
    let (menus, actions) = tokio::join!(
        atspi::menu_commands(pid, &title, named),
        app_bus::commands(pid)
    );
    let (menus, cut) = menus.unwrap_or_default();
    let all = merged(menus, actions);
    if all.is_empty() {
        return Err(failure(format!(
            "\"{title}\" does not publish its commands. Read its controls with ui_snapshot, then use ui_press, or press_keys for a keyboard shortcut."
        )));
    }
    Ok((window, all, cut))
}
fn listed(choice: &Choice) -> String {
    let mark = match (choice.enabled, choice.checked) {
        (false, _) => " [unavailable]",
        (_, Some(true)) => " [on]",
        (_, Some(false)) => " [off]",
        _ => "",
    };
    format!("{}{mark}", choice.label)
}
/// One line per menu, in menu order, within `MAX_LIST_CHARS`.
fn listing(all: &[Choice]) -> String {
    let mut groups: Vec<(&str, Vec<String>)> = vec![];
    for choice in all {
        match groups.iter_mut().find(|(g, _)| *g == choice.group) {
            Some((_, rows)) => rows.push(listed(choice)),
            None => groups.push((&choice.group, vec![listed(choice)])),
        }
    }
    let mut lines = vec![];
    let mut left = vec![];
    let mut used = 0;
    for (group, rows) in groups {
        let name = if group.is_empty() { "Menu bar" } else { group };
        let line = format!("{name}: {}", rows.join(" | "));
        let size = line.chars().count();
        if used + size > MAX_LIST_CHARS {
            left.push(format!("{name} ({})", rows.len()));
            continue;
        }
        used += size;
        lines.push(line);
    }
    if !left.is_empty() {
        lines.push(format!(
            "[Not shown: {}. Pass search to find a command there.]",
            left.join(", ")
        ));
    }
    lines.join("\n")
}
fn matching(all: &[Choice], search: &str) -> Vec<Choice> {
    let words: Vec<String> = search
        .to_lowercase()
        .split_whitespace()
        .map(str::to_owned)
        .collect();
    all.iter()
        .filter(|c| {
            let hay = format!("{} {}", c.name, c.label).to_lowercase();
            words.iter().all(|w| hay.contains(w))
        })
        .cloned()
        .collect()
}
async fn app_commands(a: &Value) -> Result<String> {
    let (window, all, cut) = read(a, true).await?;
    let title = text(&window["title"]);
    let search = a["search"].as_str().unwrap_or_default().trim();
    let shown = matching(&all, search);
    if shown.is_empty() {
        return Ok(format!(
            "None of the {} commands of \"{title}\" match '{search}'. Try another word, or omit search to see them all.",
            all.len()
        ));
    }
    let ready = shown.iter().filter(|c| c.enabled).count();
    let mut lines = vec![format!(
        "\"{title}\" ({}), window id {}: {} command(s){}, {ready} available now. Run one with run_app_command, naming its menu too, such as \"{}\".",
        text(&window["app"]),
        text(&window["id"]),
        shown.len(),
        if search.is_empty() {
            String::new()
        } else {
            format!(" matching '{search}'")
        },
        shown[0].name
    )];
    lines.push(listing(&shown));
    if cut {
        lines.push("[the application has more menu entries than could be read]".into());
    }
    Ok(lines.join("\n"))
}
/// The one command `wanted` names.
fn find<'a>(all: &'a [Choice], wanted: &str) -> std::result::Result<&'a Choice, String> {
    let key = plain(wanted);
    let named: Vec<&Choice> = all
        .iter()
        .filter(|c| c.name == wanted.trim() || plain(&c.name) == key)
        .collect();
    let found = if named.is_empty() {
        all.iter()
            .filter(|c| match &c.source {
                Source::Menu(_) => plain(&c.label) == key,
                Source::Bus(b) => !b.label.is_empty() && plain(&b.label) == key,
            })
            .collect()
    } else {
        named
    };
    let names = |list: &[&Choice]| {
        list.iter()
            .take(MAX_CANDIDATES)
            .map(|c| format!("\"{}\"", c.name))
            .collect::<Vec<_>>()
            .join(", ")
    };
    match found.as_slice() {
        [one] => Ok(one),
        [] => {
            let near = matching(all, &key.replace('>', " "));
            let near: Vec<&Choice> = near.iter().collect();
            Err(if near.is_empty() {
                format!("no command is named '{wanted}'. Call app_commands to see them.")
            } else {
                format!(
                    "no command is named '{wanted}'. Close matches: {}.",
                    names(&near)
                )
            })
        }
        many => Err(format!(
            "{} commands are named '{wanted}'. Use the full name: {}.",
            many.len(),
            names(many)
        )),
    }
}
/// A label or action name that deletes, resets or ends something.
fn destructive(name: &str) -> bool {
    gui::DANGER_LABEL.is_match(&name.replace(['_', '-', '.'], " "))
}
fn wanted(a: &Value) -> Result<&str> {
    a["command"]
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| failure("'command' is required: a command's name from app_commands"))
}
/// The call's risk before approval, or `None` for the catalog's.
pub(super) async fn classify(name: &str, a: &Value) -> Option<&'static str> {
    if name != "run_app_command" {
        return None;
    }
    let wanted = wanted(a).ok()?;
    if destructive(wanted) {
        return Some("danger");
    }
    let (_, all, _) = read(a, false).await.ok()?;
    let choice = find(&all, wanted).ok()?;
    (destructive(&choice.name) || destructive(&choice.label)).then_some("danger")
}
async fn run_app_command(a: &Value) -> Result<String> {
    let wanted = wanted(a)?;
    let (window, all, _) = read(a, false).await?;
    let title = text(&window["title"]);
    let choice = find(&all, wanted).map_err(|why| failure(format!("In \"{title}\", {why}")))?;
    let name = &choice.name;
    if !choice.enabled {
        return Err(failure(format!(
            "\"{name}\" is not available in \"{title}\" right now. It may need a selection or an open document first."
        )));
    }
    let pid = gui::pid(&window);
    let before = windows::windows_of_process(pid).await;
    let value = &a["value"];
    match &choice.source {
        Source::Menu(_) if !value.is_null() => {
            return Err(failure(format!("\"{name}\" takes no value.")));
        }
        Source::Menu(command) => {
            atspi::press(&command.element)
                .await
                .map_err(|e| gui::gone(e, name))?;
        }
        Source::Bus(command) => app_bus::activate(command, value).await?,
    }
    tokio::time::sleep(PRESS_SETTLE).await;
    let changes = gui::window_changes(pid, &before).await;
    let now = match (&choice.source, choice.checked) {
        (_, None) => None,
        (Source::Menu(command), _) => atspi::checked(&command.element).await,
        (Source::Bus(command), _) => app_bus::checked(command).await,
    };
    let result = match (changes.is_empty(), now) {
        (_, Some(on)) => format!(
            "It is now {}. {changes}",
            if on { "on" } else { "off" }
        ),
        (false, None) => format!("{changes} Continue in that window with ui_snapshot if needed."),
        (true, None) => {
            "No window opened or closed. Check the result with ui_snapshot or the saved file before saying it worked.".into()
        }
    };
    Ok(format!("Sent \"{name}\" to \"{title}\". {}", result.trim()))
}
pub(super) async fn run(name: &str, a: &Value) -> Result<String> {
    if name == "app_commands" {
        app_commands(a).await
    } else {
        run_app_command(a).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn choice(name: &str, enabled: bool, checked: Option<bool>) -> Choice {
        let path: Vec<String> = name.split(" > ").map(str::to_owned).collect();
        from_menu(MenuCommand {
            element: atspi::sample(path.last().unwrap()),
            path,
            enabled,
            checked,
        })
    }
    fn menus() -> Vec<Choice> {
        vec![
            choice("File > Save", false, None),
            choice("File > Save As…", true, None),
            choice("File > Export > PDF...", true, None),
            choice("Edit > Copy", true, None),
            choice("Table > Copy", true, None),
            choice("View > Word Wrap", true, Some(true)),
        ]
    }
    #[test]
    fn names_resolve_without_guessing() {
        let all = menus();
        let name = |w: &str| find(&all, w).map(|c| c.name.clone());
        assert_eq!(name("file>save as").unwrap(), "File > Save As…");
        assert_eq!(name("PDF").unwrap(), "File > Export > PDF...");
        assert_eq!(name("Save").unwrap(), "File > Save");
        let twice = name("Copy").unwrap_err();
        assert!(
            twice.contains("\"Edit > Copy\", \"Table > Copy\""),
            "{twice}"
        );
        let near = name("Wrap").unwrap_err();
        assert!(
            near.contains("Close matches: \"View > Word Wrap\""),
            "{near}"
        );
        assert!(name("Print").unwrap_err().contains("Call app_commands"));
    }
    #[test]
    fn an_action_the_menus_show_is_listed_once() {
        let menus = [
            ("File", "Save As…"),
            ("File", "Open Recent"),
            ("Go", "Home"),
        ]
        .map(|(menu, label)| MenuCommand {
            element: atspi::sample(label),
            path: vec![menu.into(), label.into()],
            enabled: true,
            checked: None,
        })
        .to_vec();
        let actions = [
            ("file_save_as", "Save the document under a new name"),
            ("file_open", "Open a document"),
            ("go_home", "Home"),
            ("app.preferences", ""),
        ]
        .map(|(id, label)| app_bus::sample(id, label))
        .to_vec();
        let names: Vec<String> = merged(menus, actions).into_iter().map(|c| c.name).collect();
        assert_eq!(
            names,
            [
                "File > Save As…",
                "File > Open Recent",
                "Go > Home",
                "file_open",
                "app.preferences"
            ]
        );
    }
    #[test]
    fn listings_group_by_menu_and_show_state() {
        assert_eq!(
            listing(&menus()),
            "File: Save [unavailable] | Save As…\nFile > Export: PDF...\nEdit: Copy\nTable: Copy\nView: Word Wrap [on]"
        );
        let many: Vec<Choice> = (0..900)
            .map(|i| {
                choice(
                    &format!("Menu {} > A long command {i}", i / 100),
                    true,
                    None,
                )
            })
            .collect();
        let text = listing(&many);
        assert!(text.chars().count() < MAX_LIST_CHARS + 400);
        assert!(
            text.ends_with("Pass search to find a command there.]"),
            "{text}"
        );
        assert_eq!(matching(&menus(), "file pdf").len(), 1);
    }
    #[test]
    fn destructive_names_need_approval() {
        for name in [
            "Edit > Delete",
            "delete_entry",
            "win.reset-all",
            "File > Don't Save",
        ] {
            assert!(destructive(name), "{name}");
        }
        for name in [
            "File > Save As…",
            "file_open",
            "app.preferences",
            "Undelete",
        ] {
            assert!(!destructive(name), "{name}");
        }
    }
}
