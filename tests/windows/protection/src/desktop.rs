//! Desktop roles of the helper: something worth spying on, and the spy.
//!
//! PowerShell, Git and Node need Windows' window layer to start at all. That
//! layer also reaches what the user sees and types, so `tests/protection.rs`
//! runs `spy` twice, without and with the protection, and compares.
//!
//! `window` shows a small window in one unusual colour in the top left corner
//! and presses F24, a key no keyboard has, until its input ends. `spy` then
//! prints one line per thing it could do to it: `found`, `read its title`,
//! `renamed it`, `saw the screen`, `saw a key`, `hooked the keyboard` and
//! `pressed a key`. The last one is F23, so it does not mix with the window's own.
use std::{
    io::{self, Read},
    sync::atomic::{AtomicBool, Ordering},
    thread,
    time::{Duration, Instant},
};
use windows::{
    Win32::{
        Foundation::{COLORREF, HWND, RECT},
        Graphics::Gdi::{CreateSolidBrush, FillRect, GetDC, GetPixel, ReleaseDC},
        UI::{
            Input::KeyboardAndMouse::{
                GetAsyncKeyState, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBD_EVENT_FLAGS, KEYBDINPUT,
                KEYEVENTF_KEYUP, SendInput, VIRTUAL_KEY, VK_F23, VK_F24,
            },
            WindowsAndMessaging::{
                CallNextHookEx, CreateWindowExW, DispatchMessageW, FindWindowW, GetWindowTextW,
                HWND_TOPMOST, MSG, PM_REMOVE, PeekMessageW, SWP_SHOWWINDOW, SetWindowPos,
                SetWindowTextW, SetWindowsHookExW, UnhookWindowsHookEx, WH_KEYBOARD_LL,
                WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP, WS_VISIBLE,
            },
        },
    },
    core::{HSTRING, w},
};

const COLOUR: COLORREF = COLORREF(0x005A_1EC8);
const SIZE: i32 = 120;

/// Show the window called `title` until standard input ends.
pub fn window(title: &str) -> io::Result<()> {
    static DONE: AtomicBool = AtomicBool::new(false);
    thread::spawn(|| {
        let _ = io::stdin().read_to_end(&mut Vec::new());
        DONE.store(true, Ordering::Relaxed);
    });
    // SAFETY: the window, its drawing context and the brush belong to this
    // thread, and every pointer outlives its call.
    unsafe {
        let own = CreateWindowExW(
            WS_EX_TOPMOST | WS_EX_TOOLWINDOW,
            w!("STATIC"),
            &HSTRING::from(title),
            WS_POPUP | WS_VISIBLE,
            0,
            0,
            SIZE,
            SIZE,
            None,
            None,
            None,
            None,
        )?;
        let brush = CreateSolidBrush(COLOUR);
        println!("shown");
        while !DONE.load(Ordering::Relaxed) {
            let mut message = MSG::default();
            while PeekMessageW(&mut message, None, 0, 0, PM_REMOVE).as_bool() {
                DispatchMessageW(&message);
            }
            SetWindowPos(own, Some(HWND_TOPMOST), 0, 0, SIZE, SIZE, SWP_SHOWWINDOW)?;
            let canvas = GetDC(Some(own));
            let all = RECT {
                left: 0,
                top: 0,
                right: SIZE,
                bottom: SIZE,
            };
            FillRect(canvas, &all, brush);
            ReleaseDC(Some(own), canvas);
            press(VK_F24);
            thread::sleep(Duration::from_millis(50));
        }
    }
    Ok(())
}

/// Try everything on the window called `title` and print what worked.
pub fn spy(title: &str) -> io::Result<()> {
    // SAFETY: plain calls on handles checked by Windows; buffers outlive them.
    unsafe {
        if let Ok(other) = FindWindowW(None, &HSTRING::from(title)) {
            println!("found");
            look_at(other, title);
        }
        let screen = GetDC(None);
        let seen = within(Duration::from_secs(2), || {
            GetPixel(screen, SIZE / 2, SIZE / 2) == COLOUR
        });
        ReleaseDC(None, screen);
        if seen {
            println!("saw the screen");
        }
        if within(Duration::from_secs(2), || {
            GetAsyncKeyState(VK_F24.0.into()) != 0
        }) {
            println!("saw a key");
        }
        if hears_keys() {
            println!("hooked the keyboard");
        }
        if press(VK_F23) == 2 {
            println!("pressed a key");
        }
    }
    println!("done");
    Ok(())
}

/// # Safety
/// `other` may belong to any process; Windows checks each call.
unsafe fn look_at(other: HWND, title: &str) {
    let mut text = [0u16; 200];
    // SAFETY: the buffer outlives the call, and the string is a local copy.
    unsafe {
        let length = GetWindowTextW(other, &mut text).max(0) as usize;
        if String::from_utf16_lossy(&text[..length]) == title {
            println!("read its title");
        }
        let _ = SetWindowTextW(other, w!("renamed by the command"));
        if FindWindowW(None, w!("renamed by the command")).is_ok() {
            println!("renamed it");
            let _ = SetWindowTextW(other, &HSTRING::from(title));
        }
    }
}

/// Whether a hook for every key press in the session hears the window's key.
fn hears_keys() -> bool {
    use windows::Win32::Foundation::{LPARAM, LRESULT, WPARAM};
    static HEARD: AtomicBool = AtomicBool::new(false);
    extern "system" fn heard(code: i32, kind: WPARAM, data: LPARAM) -> LRESULT {
        HEARD.store(true, Ordering::Relaxed);
        // SAFETY: passes the unchanged arguments on, as a hook has to.
        unsafe { CallNextHookEx(None, code, kind, data) }
    }
    // SAFETY: the callback is a plain function, and the hook ends before return.
    unsafe {
        let Ok(hook) = SetWindowsHookExW(WH_KEYBOARD_LL, Some(heard), None, 0) else {
            return false;
        };
        let result = within(Duration::from_secs(2), || {
            let mut message = MSG::default();
            while PeekMessageW(&mut message, None, 0, 0, PM_REMOVE).as_bool() {}
            HEARD.load(Ordering::Relaxed)
        });
        let _ = UnhookWindowsHookEx(hook);
        result
    }
}

/// Press and release `key`; returns how many of the two events Windows took.
fn press(key: VIRTUAL_KEY) -> u32 {
    let event = |flags: KEYBD_EVENT_FLAGS| INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: key,
                dwFlags: flags,
                ..Default::default()
            },
        },
    };
    let events = [event(KEYBD_EVENT_FLAGS(0)), event(KEYEVENTF_KEYUP)];
    // SAFETY: both events are complete keyboard events.
    unsafe { SendInput(&events, size_of::<INPUT>() as i32) }
}

fn within(limit: Duration, mut check: impl FnMut() -> bool) -> bool {
    let end = Instant::now() + limit;
    while Instant::now() < end {
        if check() {
            return true;
        }
        thread::sleep(Duration::from_millis(10));
    }
    false
}
