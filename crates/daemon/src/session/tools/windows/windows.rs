//! Windows of a Windows desktop, for the window tools. `linux.rs` offers the same
//! functions, with the same answers in JSON.
//!
//! `happy_bot_platform::windows::window` finds and moves the windows. Here a
//! request picks one of them, by the rules that `scripts.rs` has for KWin. The
//! answers show where a window really is afterwards, because a program may limit
//! its size. Not here: turning on fullscreen, which each program does in its own
//! way, moving to another virtual desktop, for which Windows has no documented way,
//! and reading what a window shows.
use super::{Act, Fault, Result, Value, failure, json};
use crate::session::tools::gate::work;
use happy_bot_platform::{
    displays::{self, Display, Frame},
    window::{self, Place, Window},
};
use std::io;

/// Windows of other programs cannot be read yet, so there is nothing to hint at.
pub(super) const FOCUSED_WINDOW_HINT: &str = "";
pub(super) const LISTED_HINT: &str = "";
pub(super) const STATES: &[&str] = &["minimized", "keep_above"];

fn problem(e: io::Error) -> Fault {
    match e.kind() {
        io::ErrorKind::NotFound => failure("the window is closed"),
        io::ErrorKind::TimedOut => failure("the application does not respond"),
        io::ErrorKind::PermissionDenied => failure(
            "Windows does not let Happy Bot change this window. Its application may run as administrator.",
        ),
        _ => failure(format!("Windows did not do it: {e}")),
    }
}
fn described(w: &Window) -> Value {
    json!({
        "id": w.id.to_string(), "title": w.title, "app": w.app, "pid": w.pid,
        "x": w.frame.x, "y": w.frame.y, "width": w.frame.width, "height": w.frame.height,
        "minimized": w.minimized, "maximized": w.maximized, "fullscreen": w.fullscreen,
        "active": w.active, "screen": w.display
    })
}
/// The windows of the current virtual desktop, described. `dialogs` adds those.
pub(in crate::session::tools) async fn all(dialogs: bool) -> Result<Vec<Value>> {
    work(move || {
        let all = window::list();
        let shown = all.iter().filter(|w| dialogs || !w.dialog);
        Ok(shown.map(described).collect())
    })
    .await
}
/// The window the user is working in: the one with the keyboard, or the one behind
/// Happy Bot. A window that always stays in front is not taken for it.
fn working(all: &[Window]) -> Option<&Window> {
    let theirs = || all.iter().filter(|w| !w.ours && !w.minimized);
    theirs()
        .find(|w| w.active)
        .or_else(|| theirs().find(|w| !w.above))
        .or_else(|| theirs().next())
}
pub(super) async fn current() -> Result<Value> {
    work(|| Ok(working(&window::list()).map_or(Value::Null, described))).await
}
/// The windows that `wanted` names: by id, by the whole title if it is only looked
/// at, by the application, or by a part of either.
fn matching<'a>(all: &'a [Window], wanted: &str, inspect: bool) -> Vec<&'a Window> {
    if matches!(wanted, "" | "current") {
        return working(all).into_iter().collect();
    }
    if let Some(found) = all.iter().find(|w| w.id.to_string() == wanted) {
        return vec![found];
    }
    let wanted = wanted.to_lowercase();
    let pick = |rule: &dyn Fn(&Window) -> bool| -> Vec<&'a Window> {
        all.iter()
            .filter(|w| (inspect || !w.dialog) && rule(w))
            .collect()
    };
    if inspect {
        let titled = pick(&|w| w.title.to_lowercase() == wanted);
        if !titled.is_empty() {
            return titled;
        }
    }
    let named = pick(&|w| w.app.to_lowercase() == wanted);
    if named.len() == 1 {
        return named;
    }
    pick(&|w| w.app.to_lowercase().contains(&wanted) || w.title.to_lowercase().contains(&wanted))
}
/// The display that a request names, by its own name or the one of its monitor.
fn display<'a>(all: &'a [Display], wanted: &str) -> Option<&'a Display> {
    let same = |name: &str| name.eq_ignore_ascii_case(wanted.trim());
    all.iter()
        .find(|d| same(&d.name))
        .or_else(|| all.iter().find(|d| same(&d.monitor)))
}
/// The place of a layout within the free area of a display.
fn arranged(layout: &str, area: Frame) -> Frame {
    let (half_width, half_height) = (area.width / 2, area.height / 2);
    let mut frame = area;
    if layout == "center" {
        frame.width = area.width * 6 / 10;
        frame.height = area.height * 7 / 10;
        frame.x += (area.width - frame.width) / 2;
        frame.y += (area.height - frame.height) / 2;
        return frame;
    }
    if layout.contains("left") {
        frame.width = half_width;
    }
    if layout.contains("right") {
        frame.x += half_width;
        frame.width -= half_width;
    }
    if layout.contains("top") {
        frame.height = half_height;
    }
    if layout.contains("bottom") {
        frame.y += half_height;
        frame.height -= half_height;
    }
    frame
}
/// Returns `{window}`, or `{matched, candidates}` unless exactly one matches, or
/// `{error, screens}`.
pub(super) async fn act(args: Value, act: Act) -> Result<Value> {
    work(move || {
        let all = window::list();
        let inspect = args["inspect"] == true;
        let found = matching(&all, args["window"].as_str().unwrap_or_default(), inspect);
        let [found] = found[..] else {
            let shown = if found.is_empty() && !inspect {
                all.iter().filter(|w| !w.dialog).collect()
            } else {
                found.clone()
            };
            let candidates: Vec<_> = shown.into_iter().map(described).collect();
            return Ok(json!({"matched":found.len(),"candidates":candidates}));
        };
        let after = match act {
            Act::Look => found.clone(),
            Act::Focus => {
                if !window::focus(found.id).map_err(problem)? {
                    return Err(failure(
                        "Windows keeps another window in front. The button of the wanted one may blink in the taskbar",
                    ));
                }
                window::look(found.id).unwrap_or_else(|| found.clone())
            }
            Act::Close => {
                window::close(found.id).map_err(problem)?;
                found.clone()
            }
            Act::Arrange => {
                let displays = displays::list();
                let wanted = args["screen"].as_str();
                let there = display(&displays, wanted.unwrap_or(&found.display));
                let Some(there) = there else {
                    let names: Vec<_> = displays.iter().map(|d| &d.name).collect();
                    let error = format!("no screen named {}", wanted.unwrap_or("this"));
                    return Ok(json!({"error":error,"screens":names}));
                };
                match args["layout"].as_str().unwrap_or_default() {
                    "maximize" => window::maximize(found.id, Some(there)),
                    "restore" => window::restore(found.id),
                    layout => window::put(found.id, arranged(layout, there.area)),
                }
                .map_err(problem)?
            }
            Act::Move => {
                let wanted = |name: &str, now: i32| {
                    let value = args[name].as_i64().map(i32::try_from);
                    value.unwrap_or(Ok(now)).map_err(|_| failure(format!("'{name}' is too large")))
                };
                let now = found.frame;
                let frame = Frame {
                    x: wanted("x", now.x)?,
                    y: wanted("y", now.y)?,
                    width: wanted("width", now.width)?,
                    height: wanted("height", now.height)?,
                };
                let after = window::put(found.id, frame).map_err(problem)?;
                if after.frame == now && frame != now {
                    return Err(failure("the application keeps its window where it is"));
                }
                after
            }
            Act::Change => {
                let mut after = found.clone();
                if let Some(above) = args["keep_above"].as_bool() {
                    after = window::keep_above(found.id, above).map_err(problem)?;
                }
                if let Some(minimized) = args["minimized"].as_bool() {
                    after = window::minimize(found.id, minimized).map_err(problem)?;
                }
                after
            }
            Act::Undo => window::put_back(found.id, place(&args)?).map_err(problem)?,
        };
        Ok(json!({"window":described(&after)}))
    })
    .await
}
/// What `Act::Undo` needs to bring back a window.
pub(super) async fn origin(now: &Value) -> Option<Value> {
    let id = number(now)?;
    work(move || {
        let Place {
            frame,
            minimized,
            maximized,
            above,
        } = window::origin(id).map_err(problem)?;
        Ok(json!({
            "window": id.to_string(), "x": frame.x, "y": frame.y, "width": frame.width,
            "height": frame.height, "minimized": minimized, "maximized": maximized,
            "above": above
        }))
    })
    .await
    .ok()
}
fn place(data: &Value) -> Result<Place> {
    let number = |name: &str| {
        let value = data[name].as_i64().and_then(|v| i32::try_from(v).ok());
        value.ok_or_else(|| failure("the former place of the window is not known"))
    };
    Ok(Place {
        frame: Frame {
            x: number("x")?,
            y: number("y")?,
            width: number("width")?,
            height: number("height")?,
        },
        minimized: data["minimized"] == true,
        maximized: data["maximized"] == true,
        above: data["above"] == true,
    })
}
fn number(window: &Value) -> Option<window::Id> {
    window["id"].as_str()?.parse().ok()
}
pub(super) async fn still_open(id: &str) -> bool {
    let Ok(id) = id.parse() else { return false };
    work(move || Ok(window::is_open(id))).await.unwrap_or(true)
}
/// The windows of one process, with its dialogs.
pub(super) async fn windows_of_process(pid: i64) -> Vec<Value> {
    let all = all(true).await.unwrap_or_default();
    all.into_iter().filter(|w| w["pid"] == pid).collect()
}

pub(in crate::session::tools) async fn show_desktop(show: bool) -> Result<()> {
    let done = work(move || window::show_desktop(show).map_err(problem)).await?;
    if done {
        return Ok(());
    }
    Err(failure(if show {
        "not every window could be minimized"
    } else {
        "Windows brought no window back. It only remembers those that were hidden together"
    }))
}
/// Ask every window to close whose application and title have none of `keep`, in
/// small letters. Returns the ones that were asked. Happy Bot, with the chat that
/// this comes from, stays.
pub(in crate::session::tools) async fn close_others(keep: &[String]) -> Result<Vec<String>> {
    let keep = keep.to_vec();
    work(move || {
        let kept = |w: &Window| {
            let name = format!("{} {}", w.app, w.title).to_lowercase();
            w.ours || w.dialog || keep.iter().any(|k| name.contains(k))
        };
        let others = window::list().into_iter().filter(|w| !kept(w));
        Ok(others
            .filter(|w| window::close(w.id).is_ok())
            .map(|w| format!("{}: {}", w.app, w.title))
            .collect())
    })
    .await
}
/// Only titles are known here.
pub(in crate::session::tools) async fn shown_text(_: &Value, _: &str) -> Option<String> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn window(id: usize, app: &str, title: &str) -> Window {
        Window {
            id,
            title: title.into(),
            app: app.into(),
            pid: 1,
            frame: Frame::default(),
            minimized: false,
            maximized: false,
            fullscreen: false,
            active: false,
            above: false,
            dialog: false,
            ours: false,
            display: "DISPLAY1".into(),
        }
    }
    #[test]
    fn a_request_names_one_window() {
        let mut all = vec![
            window(10, "happy-bot-ui", "Happy Bot"),
            window(11, "Taskmgr", "Task Manager"),
            window(12, "notepad", "list.txt - Notepad"),
            window(13, "notepad", "Notepad"),
            window(14, "firefox", "How to use notepad"),
        ];
        (all[0].ours, all[0].active) = (true, true);
        all[1].above = true;
        all[3].dialog = true;
        let find = |wanted: &str, inspect| -> Vec<usize> {
            let found = matching(&all, wanted, inspect);
            found.iter().map(|w| w.id).collect()
        };
        assert_eq!(find("current", false), [12]);
        assert_eq!(find("", false), [12]);
        assert_eq!(find("14", false), [14]);
        // An id reaches a dialog, and so does looking.
        assert_eq!(find("13", false), [13]);
        assert_eq!(find("Notepad", true), [13]);
        assert_eq!(find("NOTEPAD", false), [12]);
        assert_eq!(find("list", false), [12]);
        assert_eq!(find("use", false), [14]);
        assert_eq!(find("o", false), [10, 12, 14]);
        assert!(find("excel", false).is_empty());
        all[4].active = true;
        assert_eq!(working(&all).unwrap().id, 14);
    }

    #[test]
    fn layouts_fill_the_area_without_gaps() {
        let area = Frame {
            x: -1921,
            y: 10,
            width: 1921,
            height: 1001,
        };
        let place = |layout| arranged(layout, area);
        let (left, right) = (place("left"), place("right"));
        assert_eq!(left.x + left.width, right.x);
        assert_eq!(left.width + right.width, area.width);
        assert_eq!((left.height, right.y), (area.height, area.y));
        let (above, below) = (place("top-right"), place("bottom-right"));
        assert_eq!((above.x, above.width), (right.x, right.width));
        assert_eq!(above.y + above.height, below.y);
        assert_eq!(above.height + below.height, area.height);
        let center = place("center");
        assert!(center.x > area.x && center.width < area.width);
        let numbers = json!({"x":1,"y":2,"width":3,"height":4,"maximized":true});
        let back = super::place(&numbers).unwrap();
        assert!(back.maximized && !back.minimized && back.frame.height == 4);
        assert!(super::place(&json!({"x":1})).is_err());
        assert_eq!(described(&window(5, "a", "b"))["id"], "5");
    }
}
