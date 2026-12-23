//! The windows of all programs: which are open, where they are, and moving them.
//!
//! `list` returns what a person would call a window: it can be seen or is
//! minimized, has a title and lies on the current virtual desktop. The one in
//! front comes first. A `Frame` is the edge that a person sees, in real pixels.
//! Windows adds an invisible border around it for the mouse, which `margins`
//! measures.
//!
//! Nothing here waits for the program that owns a window, because it may hang.
//! A change is requested, and `settle` watches for a moment whether it took
//! effect. The caller reads the result from the window that is returned: a program
//! may limit its size, and Windows protects those of an administrator. Everything
//! here blocks for that moment.
use super::{
    com::{Apartment, Object},
    displays::{self, Display, Frame, Pixels},
    running,
};
use std::{
    ffi::c_void,
    io,
    mem::size_of,
    thread::sleep,
    time::{Duration, Instant},
};
use windows::{
    Win32::{
        Foundation::{HWND, LPARAM, RECT, WPARAM},
        Graphics::{
            Dwm::{
                DWMWA_CLOAKED, DWMWA_EXTENDED_FRAME_BOUNDS, DWMWINDOWATTRIBUTE,
                DwmGetWindowAttribute,
            },
            Gdi::{MONITOR_DEFAULTTONEAREST, MonitorFromWindow},
        },
        UI::{
            Input::KeyboardAndMouse::{INPUT, INPUT_MOUSE, SendInput},
            WindowsAndMessaging::{
                EnumChildWindows, EnumWindows, GA_ROOT, GA_ROOTOWNER, GW_OWNER, GWL_EXSTYLE,
                GWL_STYLE, GetAncestor, GetClassNameW, GetForegroundWindow, GetLastActivePopup,
                GetWindow, GetWindowLongPtrW, GetWindowPlacement, GetWindowRect, GetWindowTextW,
                GetWindowThreadProcessId, HWND_NOTOPMOST, HWND_TOPMOST, IsHungAppWindow, IsIconic,
                IsWindow, IsWindowVisible, IsZoomed, PostMessageW, SET_WINDOW_POS_FLAGS,
                SHOW_WINDOW_CMD, SW_MAXIMIZE, SW_RESTORE, SW_SHOWMINNOACTIVE, SW_SHOWNOACTIVATE,
                SWP_ASYNCWINDOWPOS, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOOWNERZORDER, SWP_NOSIZE,
                SWP_NOZORDER, SetForegroundWindow, SetWindowPos, ShowWindowAsync, WINDOWPLACEMENT,
                WM_CLOSE, WPF_RESTORETOMAXIMIZED, WS_CAPTION, WS_EX_APPWINDOW, WS_EX_NOACTIVATE,
                WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_MINIMIZEBOX,
            },
        },
    },
    core::{BOOL, Error},
};

/// Windows' number for a window. It may be given to another one after this is closed.
pub type Id = usize;

/// How long a program may take to follow a request.
const SETTLE: Duration = Duration::from_millis(1500);
const LOOK: Duration = Duration::from_millis(25);
/// The programs that show the desktop, the taskbar and the Start menu.
const SHELL: &[&str] = &[
    "Progman",
    "WorkerW",
    "Shell_TrayWnd",
    "Shell_SecondaryTrayWnd",
];
/// The app window of Happy Bot.
const OURS: &str = "happy-bot-ui";

#[derive(Clone, Debug)]
pub struct Window {
    pub id: Id,
    pub title: String,
    /// The name of the program's file without the ending, such as `firefox`.
    pub app: String,
    pub pid: u32,
    /// Where it is, or would be if it were not minimized.
    pub frame: Frame,
    pub minimized: bool,
    pub maximized: bool,
    /// It covers a whole display and has no title bar.
    pub fullscreen: bool,
    /// It has the keyboard. Windows also says so of one that was just minimized,
    /// which does not count.
    pub active: bool,
    /// It stays in front of the others.
    pub above: bool,
    /// It belongs to another window.
    pub dialog: bool,
    /// It is Happy Bot's own.
    pub ours: bool,
    /// The display that shows most of it, such as `DISPLAY1`.
    pub display: String,
}
/// What `put_back` needs to undo a change. The frame has the invisible border.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Place {
    pub frame: Frame,
    pub minimized: bool,
    pub maximized: bool,
    pub above: bool,
}

/// Every window handle of the desktop, the one in front first.
pub(super) fn handles() -> Vec<HWND> {
    let mut all: Vec<HWND> = Vec::new();
    // SAFETY: `add` is only called before this returns.
    let _ = unsafe { EnumWindows(Some(add), LPARAM(&raw mut all as isize)) };
    all
}
unsafe extern "system" fn add(window: HWND, all: LPARAM) -> BOOL {
    // SAFETY: the callers pass a list that outlives the calls.
    unsafe { (*(all.0 as *mut Vec<HWND>)).push(window) };
    true.into()
}
pub(super) fn owner(window: HWND) -> Option<HWND> {
    // SAFETY: a plain call. A window that is gone has no owner.
    unsafe { GetWindow(window, GW_OWNER) }.ok()
}
pub(super) fn visible(window: HWND) -> bool {
    // SAFETY: as in `owner`.
    unsafe { IsWindowVisible(window) }.as_bool()
}
pub(super) fn process(window: HWND) -> u32 {
    let mut pid = 0;
    // SAFETY: the number is valid for writing.
    unsafe { GetWindowThreadProcessId(window, Some(&mut pid)) };
    pid
}

/// The windows of the current virtual desktop, the one in front first.
pub fn list() -> Vec<Window> {
    let _pixels = Pixels::exact();
    let displays = displays::list();
    handles()
        .into_iter()
        .filter(|window| ordinary(*window))
        .map(|window| describe(window, &displays))
        .collect()
}
/// One window, whether or not `list` would name it.
pub fn look(id: Id) -> Option<Window> {
    let _pixels = Pixels::exact();
    is_open(id).then(|| describe(handle(id), &displays::list()))
}
/// Whether it still exists and can be seen.
pub fn is_open(id: Id) -> bool {
    // SAFETY: a plain call, meant for numbers that may be out of date.
    unsafe { IsWindow(Some(handle(id))) }.as_bool() && visible(handle(id))
}
fn handle(id: Id) -> HWND {
    HWND(id as *mut c_void)
}
fn style(window: HWND) -> (u32, u32) {
    // SAFETY: plain calls. A window that is gone has no style.
    unsafe {
        (
            GetWindowLongPtrW(window, GWL_STYLE) as u32,
            GetWindowLongPtrW(window, GWL_EXSTYLE) as u32,
        )
    }
}
/// The rules by which Windows itself fills its list of windows (Alt+Tab).
fn ordinary(window: HWND) -> bool {
    let (_, extra) = style(window);
    let has = |flag: u32| extra & flag != 0;
    let mut cloaked = 0u32;
    // Programs that wait in the background and windows of other virtual desktops
    // are visible to the system, but not shown.
    let _ = attribute(window, DWMWA_CLOAKED, &mut cloaked);
    visible(window)
        && cloaked == 0
        && (has(WS_EX_APPWINDOW.0) || !has(WS_EX_TOOLWINDOW.0) && !has(WS_EX_NOACTIVATE.0))
        && !title(window).is_empty()
        && !SHELL.contains(&class(window).as_str())
}
fn attribute<T>(window: HWND, what: DWMWINDOWATTRIBUTE, value: &mut T) -> bool {
    let size = size_of::<T>() as u32;
    // SAFETY: the value has the size that Windows is told.
    unsafe { DwmGetWindowAttribute(window, what, (&raw mut *value).cast(), size) }.is_ok()
}
/// Windows keeps the titles of other programs' windows, so none is asked.
fn title(window: HWND) -> String {
    let mut text = [0; 512];
    // SAFETY: the list and its length go together.
    let length = unsafe { GetWindowTextW(window, &mut text) };
    String::from_utf16_lossy(&text[..length.max(0) as usize])
        .trim()
        .to_owned()
}
fn class(window: HWND) -> String {
    let mut text = [0; 256];
    // SAFETY: the list and its length go together.
    let length = unsafe { GetClassNameW(window, &mut text) };
    String::from_utf16_lossy(&text[..length.max(0) as usize])
}
/// The program a window belongs to. Apps from the Store lie in a frame of
/// Windows, and only the window inside is their own.
fn program(window: HWND) -> (u32, String) {
    let pid = process(window);
    let name = |pid| {
        let file = running::file(pid)?;
        Some(file.file_stem()?.to_string_lossy().into_owned())
    };
    let app = name(pid).unwrap_or_default();
    if !app.eq_ignore_ascii_case("ApplicationFrameHost") {
        return (pid, app);
    }
    let mut inside: Vec<HWND> = Vec::new();
    // SAFETY: `add` is only called before this returns.
    let _ = unsafe { EnumChildWindows(Some(window), Some(add), LPARAM(&raw mut inside as isize)) };
    inside
        .into_iter()
        .map(process)
        .find(|other| *other != pid && *other != 0)
        .and_then(|pid| Some((pid, name(pid)?)))
        .unwrap_or((pid, app))
}
fn describe(window: HWND, displays: &[Display]) -> Window {
    let (style, extra) = style(window);
    let (pid, app) = program(window);
    // SAFETY: plain calls. A window that is gone is neither.
    let (minimized, maximized, front, display) = unsafe {
        (
            IsIconic(window).as_bool(),
            IsZoomed(window).as_bool(),
            GetAncestor(GetForegroundWindow(), GA_ROOT),
            displays::about(MonitorFromWindow(window, MONITOR_DEFAULTTONEAREST)),
        )
    };
    let frame = if minimized {
        place(window).map(|place| place.frame).unwrap_or_default()
    } else {
        seen(window)
    };
    let display = display.map_or_else(String::new, |(name, _)| displays::short(&name).to_owned());
    let covers = displays
        .iter()
        .any(|d| d.name == display && d.whole == frame);
    Window {
        id: window.0 as Id,
        title: title(window),
        ours: app == OURS,
        app,
        pid,
        frame,
        minimized,
        maximized,
        fullscreen: covers && style & WS_CAPTION.0 != WS_CAPTION.0,
        active: front == window && !minimized,
        above: extra & WS_EX_TOPMOST.0 != 0,
        dialog: owner(window).is_some_and(visible),
        display,
    }
}
/// The edge that a person sees.
fn seen(window: HWND) -> Frame {
    let mut edge = RECT::default();
    if attribute(window, DWMWA_EXTENDED_FRAME_BOUNDS, &mut edge) {
        edge.into()
    } else {
        whole(window)
    }
}
/// The edge with the invisible border.
fn whole(window: HWND) -> Frame {
    let mut edge = RECT::default();
    // SAFETY: the rectangle is valid for writing.
    let _ = unsafe { GetWindowRect(window, &mut edge) };
    edge.into()
}

/// Wait until `done`, but not for long. Says whether it was.
fn settle(done: impl Fn() -> bool) -> bool {
    let until = Instant::now() + SETTLE;
    loop {
        if done() {
            return true;
        }
        if Instant::now() >= until {
            return false;
        }
        sleep(LOOK);
    }
}
/// The window, if its program still answers.
fn answering(id: Id) -> io::Result<HWND> {
    let window = handle(id);
    if !is_open(id) {
        return Err(io::ErrorKind::NotFound.into());
    }
    // SAFETY: a plain call.
    if unsafe { IsHungAppWindow(window) }.as_bool() {
        return Err(io::ErrorKind::TimedOut.into());
    }
    Ok(window)
}
fn ask(window: HWND, how: SHOW_WINDOW_CMD) {
    // SAFETY: a plain call that leaves a request behind.
    let _ = unsafe { ShowWindowAsync(window, how) };
}
fn position(
    window: HWND,
    behind: Option<HWND>,
    frame: Frame,
    flags: SET_WINDOW_POS_FLAGS,
) -> io::Result<()> {
    let flags = flags | SWP_ASYNCWINDOWPOS | SWP_NOACTIVATE | SWP_NOOWNERZORDER;
    let Frame {
        x,
        y,
        width,
        height,
    } = frame;
    // SAFETY: a plain call that leaves a request behind.
    unsafe { SetWindowPos(window, behind, x, y, width, height, flags) }?;
    Ok(())
}
fn now(window: HWND) -> Window {
    describe(window, &displays::list())
}
/// Neither minimized nor maximized.
fn normal(window: HWND) -> bool {
    // SAFETY: plain calls.
    unsafe { !IsIconic(window).as_bool() && !IsZoomed(window).as_bool() }
}
fn make_normal(window: HWND) {
    // One that was maximized before it was minimized first comes back as that.
    for _ in 0..2 {
        if normal(window) {
            return;
        }
        // SAFETY: a plain call.
        let minimized = || unsafe { IsIconic(window) }.as_bool();
        let was = minimized();
        ask(window, SW_SHOWNOACTIVATE);
        settle(|| normal(window) || was && !minimized());
    }
}
/// Put the edge that a person sees exactly here.
pub fn put(id: Id, frame: Frame) -> io::Result<Window> {
    let _pixels = Pixels::exact();
    let window = answering(id)?;
    make_normal(window);
    // A window changes its size and border by itself when it comes to a display
    // with another scale, so the second try starts from there.
    for _ in 0..2 {
        position(window, None, margins(window, frame), SWP_NOZORDER)?;
        if settle(|| seen(window) == frame) {
            break;
        }
    }
    Ok(now(window))
}
/// `frame` with the invisible border that the window has now.
fn margins(window: HWND, frame: Frame) -> Frame {
    let (seen, whole) = (seen(window), whole(window));
    Frame {
        x: frame.x + whole.x - seen.x,
        y: frame.y + whole.y - seen.y,
        width: frame.width + whole.width - seen.width,
        height: frame.height + whole.height - seen.height,
    }
}
/// Fill the display, or the one it is on.
pub fn maximize(id: Id, display: Option<&Display>) -> io::Result<Window> {
    let _pixels = Pixels::exact();
    let window = answering(id)?;
    if let Some(display) = display.filter(|d| d.name != now(window).display) {
        // A window is maximized where it lies.
        make_normal(window);
        let area = display.area;
        let size = seen(window);
        let frame = Frame {
            x: area.x,
            y: area.y,
            width: size.width.min(area.width),
            height: size.height.min(area.height),
        };
        position(window, None, margins(window, frame), SWP_NOZORDER)?;
        settle(|| now(window).display == display.name);
    }
    ask(window, SW_MAXIMIZE);
    // SAFETY: a plain call.
    settle(|| unsafe { IsZoomed(window) }.as_bool());
    Ok(now(window))
}
/// Neither minimized nor maximized, where it was before.
pub fn restore(id: Id) -> io::Result<Window> {
    let _pixels = Pixels::exact();
    let window = answering(id)?;
    make_normal(window);
    Ok(now(window))
}
pub fn minimize(id: Id, minimized: bool) -> io::Result<Window> {
    let _pixels = Pixels::exact();
    let window = answering(id)?;
    // SAFETY: a plain call.
    let is = || unsafe { IsIconic(window) }.as_bool();
    if is() != minimized {
        // Restoring brings back a maximized window as one.
        ask(
            window,
            if minimized {
                SW_SHOWMINNOACTIVE
            } else {
                SW_RESTORE
            },
        );
        settle(|| is() == minimized);
    }
    Ok(now(window))
}
/// Keep it in front of the others, or no longer.
pub fn keep_above(id: Id, above: bool) -> io::Result<Window> {
    let _pixels = Pixels::exact();
    let window = answering(id)?;
    let place = if above { HWND_TOPMOST } else { HWND_NOTOPMOST };
    let flags = SWP_NOMOVE | SWP_NOSIZE;
    position(window, Some(place), Frame::default(), flags)?;
    settle(|| (style(window).1 & WS_EX_TOPMOST.0 != 0) == above);
    Ok(now(window))
}
/// Bring it to the front with the keyboard. If it shows a question of its own,
/// that comes along. `false` when Windows keeps another window in front.
pub fn focus(id: Id) -> io::Result<bool> {
    let window = answering(id)?;
    // SAFETY: plain calls. `INPUT` with zeros is a mouse that does not move.
    unsafe {
        if IsIconic(window).as_bool() {
            ask(window, SW_RESTORE);
            settle(|| !IsIconic(window).as_bool());
        }
        let root = GetAncestor(window, GA_ROOTOWNER);
        let front = || GetAncestor(GetForegroundWindow(), GA_ROOTOWNER) == root;
        let wanted = GetLastActivePopup(window);
        let _ = SetForegroundWindow(wanted);
        if !front() {
            // Windows only lets the program change the front that had the last
            // input. This one is empty, and makes it this program.
            let nothing = INPUT {
                r#type: INPUT_MOUSE,
                ..Default::default()
            };
            SendInput(&[nothing], size_of::<INPUT>() as i32);
            let _ = SetForegroundWindow(wanted);
        }
        Ok(settle(front))
    }
}
/// Ask it to close, as its close button does. Its program may ask back.
pub fn close(id: Id) -> io::Result<()> {
    if !is_open(id) {
        return Err(io::ErrorKind::NotFound.into());
    }
    // SAFETY: a plain call that leaves a request behind.
    unsafe { PostMessageW(Some(handle(id)), WM_CLOSE, WPARAM(0), LPARAM(0)) }?;
    Ok(())
}

/// Where a window is, for `put_back`.
pub fn origin(id: Id) -> io::Result<Place> {
    let _pixels = Pixels::exact();
    if !is_open(id) {
        return Err(io::ErrorKind::NotFound.into());
    }
    Ok(place(handle(id))?)
}
fn place(window: HWND) -> Result<Place, Error> {
    let mut kept = WINDOWPLACEMENT {
        length: size_of::<WINDOWPLACEMENT>() as u32,
        ..Default::default()
    };
    // SAFETY: the structure carries its size. The other calls are plain.
    let (minimized, maximized) = unsafe {
        GetWindowPlacement(window, &mut kept)?;
        (IsIconic(window).as_bool(), IsZoomed(window).as_bool())
    };
    let (_, extra) = style(window);
    let mut frame = whole(window);
    if minimized || maximized {
        frame = kept.rcNormalPosition.into();
        // Windows counts these from the corner that the taskbar leaves free.
        if extra & WS_EX_TOOLWINDOW.0 == 0
            && let Some(primary) = displays::list().first()
        {
            frame.x += primary.area.x - primary.whole.x;
            frame.y += primary.area.y - primary.whole.y;
        }
    }
    Ok(Place {
        frame,
        minimized,
        maximized: maximized || minimized && kept.flags.contains(WPF_RESTORETOMAXIMIZED),
        above: extra & WS_EX_TOPMOST.0 != 0,
    })
}
/// Undo a change: bring a window back to where `origin` found it.
pub fn put_back(id: Id, to: Place) -> io::Result<Window> {
    let _pixels = Pixels::exact();
    let window = answering(id)?;
    make_normal(window);
    for _ in 0..2 {
        position(window, None, to.frame, SWP_NOZORDER)?;
        if settle(|| whole(window) == to.frame) {
            break;
        }
    }
    if (style(window).1 & WS_EX_TOPMOST.0 != 0) != to.above {
        keep_above(id, to.above)?;
    }
    if to.maximized {
        maximize(id, None)?;
    }
    if to.minimized {
        minimize(id, true)?;
    }
    Ok(now(window))
}

/// Minimize every window, or bring back those that this minimized. Says whether
/// Windows did it. A window without a minimize button stays, such as a question.
pub fn show_desktop(show: bool) -> io::Result<bool> {
    let stays = |w: &Window| w.dialog || style(handle(w.id)).0 & WS_MINIMIZEBOX.0 == 0;
    let hidden = || list().iter().all(|w| w.minimized || stays(w));
    let before = hidden();
    let _com = Apartment::enter();
    let shell = Object::create("Shell.Application")?;
    if show {
        shell.call("MinimizeAll", Vec::new())?;
        Ok(settle(hidden))
    } else {
        shell.call("UndoMinimizeALL", Vec::new())?;
        // Without any window there is nothing that could come back.
        Ok(!before || list().is_empty() || settle(|| !hidden()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::windows::stage::{DESK, Stage};
    use std::process::id;

    /// A window, alone with the desktop until the test ends.
    fn open(title: &str) -> (std::sync::MutexGuard<'static, ()>, Stage, Window) {
        let desk = DESK.lock().unwrap_or_else(|e| e.into_inner());
        let stage = Stage::open(title);
        assert!(settle(|| list().iter().any(|w| w.id == stage.id)));
        let window = look(stage.id).unwrap();
        (desk, stage, window)
    }

    /// Who has the keyboard, for the message of a failure.
    fn front() -> String {
        // SAFETY: a plain call.
        let window = unsafe { GetForegroundWindow() };
        let (class, title) = (class(window), title(window));
        format!("in front: {class} \"{title}\" of {:?}", program(window))
    }

    #[test]
    fn a_window_is_found_and_described() {
        let (_desk, stage, window) = open("Happy Bot test: Résumé");
        println!("{:#?}", list());
        assert_eq!(window.title, "Happy Bot test: Résumé");
        let me = std::env::current_exe().unwrap();
        assert_eq!(window.app, me.file_stem().unwrap().to_string_lossy());
        assert_eq!((window.pid, window.ours), (id(), false));
        assert!(!window.minimized && !window.maximized && !window.fullscreen);
        assert!(!window.dialog && !window.above);
        assert!(displays::list().iter().any(|d| d.name == window.display));
        let shown = list();
        assert!(shown.iter().all(|w| !w.title.is_empty()));
        assert!(!shown.iter().any(|w| w.title == "Program Manager"));
        close(stage.id).unwrap();
        assert!(settle(|| !is_open(stage.id)));
        assert!(look(stage.id).is_none());
        let gone = put(stage.id, window.frame).unwrap_err();
        assert_eq!(gone.kind(), io::ErrorKind::NotFound);
        assert!(!list().iter().any(|w| w.id == stage.id));
    }

    #[test]
    fn a_window_goes_exactly_where_it_should() {
        let (_desk, stage, _) = open("Happy Bot test: place");
        let area = displays::list()[0].area;
        let half = Frame {
            width: area.width / 2,
            ..area
        };
        let before = origin(stage.id).unwrap();
        assert_eq!(put(stage.id, half).unwrap().frame, half);
        // Also from a maximized and a minimized one.
        let full = maximize(stage.id, None).unwrap();
        assert!(full.maximized && !full.fullscreen, "{full:?}");
        assert!(full.frame.width >= area.width - 2, "{full:?} {area:?}");
        let small = Frame {
            x: area.x + 50,
            y: area.y + 60,
            width: 420,
            height: 300,
        };
        let there = put(stage.id, small).unwrap();
        assert!(there.frame == small && !there.maximized, "{there:?}");
        assert!(minimize(stage.id, true).unwrap().minimized);
        let there = put(stage.id, half).unwrap();
        assert!(there.frame == half && !there.minimized, "{there:?}");
        put_back(stage.id, before).unwrap();
        assert_eq!(origin(stage.id).unwrap(), before);
    }

    #[test]
    fn each_state_can_be_put_back() {
        let (_desk, stage, _) = open("Happy Bot test: undo");
        let normal = origin(stage.id).unwrap();
        maximize(stage.id, None).unwrap();
        let maximized = origin(stage.id).unwrap();
        assert!(maximized.maximized && maximized.frame == normal.frame);
        minimize(stage.id, true).unwrap();
        let minimized = origin(stage.id).unwrap();
        assert!(minimized.minimized && minimized.maximized);
        // A minimized window is still known by the place it will return to.
        let shown = look(stage.id).unwrap();
        assert!(shown.minimized && shown.frame == normal.frame, "{shown:?}");
        for place in [normal, maximized, minimized, maximized, normal] {
            put_back(stage.id, place).unwrap();
            assert_eq!(origin(stage.id).unwrap(), place);
        }
        assert!(keep_above(stage.id, true).unwrap().above);
        put_back(stage.id, normal).unwrap();
        assert_eq!(origin(stage.id).unwrap(), normal);
        restore(stage.id).unwrap();
        assert_eq!(origin(stage.id).unwrap(), normal);
    }

    #[test]
    fn a_window_comes_to_the_front() {
        let (_desk, one, _) = open("Happy Bot test: one");
        let other = Stage::open("Happy Bot test: other");
        assert!(settle(|| look(other.id).is_some()));
        for stage in [&one, &other, &one] {
            assert!(focus(stage.id).unwrap(), "{}", front());
            assert!(look(stage.id).unwrap().active);
            // Its program puts it on top a moment after it has the keyboard.
            let first = || list().into_iter().find(|w| !w.above).unwrap();
            assert!(settle(|| first().id == stage.id), "{:?}", first());
        }
        minimize(other.id, true).unwrap();
        assert!(focus(other.id).unwrap(), "{}", front());
        assert!(!look(other.id).unwrap().minimized && !look(one.id).unwrap().active);
    }

    #[test]
    fn the_desktop_is_shown_and_covered_again() {
        let (_desk, stage, _) = open("Happy Bot test: desktop");
        let before = origin(stage.id).unwrap();
        assert!(show_desktop(true).unwrap(), "{} {:#?}", front(), list());
        assert!(look(stage.id).unwrap().minimized);
        assert!(show_desktop(false).unwrap());
        assert!(settle(|| origin(stage.id).unwrap() == before));
    }
}
