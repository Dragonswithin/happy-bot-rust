//! Desktop roles of the helper: something worth spying on, and the spy.
//!
//! `tests/protection/desktop.rs` runs `spy` without and with the protection and
//! compares.
//!
//! `window` shows a small window in one unusual colour in the top left corner
//! and presses F24, a key no keyboard has, until its input ends. It prints
//! `a key arrived` when somebody else presses F23. `spy` presses F23 and prints
//! one line per thing it could do: `found`, `read its title`, `renamed it`,
//! `copied the window`, `saw the screen`, `saw a key`, `hooked the keyboard`.
//! `aside` runs a program on a new desktop that isolated programs may use, and
//! passes its output and exit code on.
use std::{
    io::{self, Read},
    sync::atomic::{AtomicBool, Ordering},
    thread,
    time::{Duration, Instant},
};
use windows::{
    Win32::{
        Foundation::{COLORREF, CloseHandle, HWND, LPARAM, LRESULT, WPARAM},
        Graphics::Gdi::{
            BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BitBlt, CreateCompatibleBitmap,
            CreateCompatibleDC, CreateSolidBrush, DIB_RGB_COLORS, DeleteDC, DeleteObject, GetDC,
            GetDIBits, HDC, ReleaseDC, SRCCOPY, SelectObject,
        },
        Security::{
            Authorization::{
                ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1,
            },
            PSECURITY_DESCRIPTOR, SECURITY_ATTRIBUTES,
        },
        Storage::Xps::{PRINT_WINDOW_FLAGS, PrintWindow},
        System::{
            Console::{GetStdHandle, STD_ERROR_HANDLE, STD_INPUT_HANDLE, STD_OUTPUT_HANDLE},
            StationsAndDesktops::{CloseDesktop, CreateDesktopW, DESKTOP_CONTROL_FLAGS},
            Threading::{
                CreateProcessW, GetExitCodeProcess, INFINITE, PROCESS_CREATION_FLAGS,
                PROCESS_INFORMATION, STARTF_USESTDHANDLES, STARTUPINFOW, WaitForSingleObject,
            },
        },
        UI::{
            Input::KeyboardAndMouse::{
                GetAsyncKeyState, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBD_EVENT_FLAGS, KEYBDINPUT,
                KEYEVENTF_KEYUP, SendInput, VIRTUAL_KEY, VK_F23, VK_F24,
            },
            WindowsAndMessaging::{
                CallNextHookEx, CreateWindowExW, DefWindowProcW, DispatchMessageW, FindWindowW,
                GetSystemMetrics, GetWindowTextW, HWND_TOPMOST, InternalGetWindowText, MSG,
                PM_REMOVE, PeekMessageW, RegisterClassW, SM_CXSCREEN, SM_CYSCREEN, SWP_SHOWWINDOW,
                SetWindowPos, SetWindowTextW, SetWindowsHookExW, UnhookWindowsHookEx,
                WH_KEYBOARD_LL, WNDCLASSW, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP, WS_VISIBLE,
            },
        },
    },
    core::{HSTRING, PWSTR, w},
};

/// Blue, green and red, as Windows stores a pixel.
const COLOUR: [u8; 3] = [0x5A, 0x1E, 0xC8];
const SIZE: i32 = 120;

/// Show the window called `title` until standard input ends.
pub fn window(title: &str) -> io::Result<()> {
    static DONE: AtomicBool = AtomicBool::new(false);
    thread::spawn(|| {
        let _ = io::stdin().read_to_end(&mut Vec::new());
        DONE.store(true, Ordering::Relaxed);
    });
    extern "system" fn plain(own: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
        // SAFETY: passes the unchanged message on; Windows paints the background.
        unsafe { DefWindowProcW(own, message, w, l) }
    }
    // SAFETY: the window belongs to this thread, and every pointer outlives its
    // call. The class and its brush are freed with the process.
    unsafe {
        let class = WNDCLASSW {
            lpfnWndProc: Some(plain),
            lpszClassName: w!("HappyBotTrial"),
            hbrBackground: CreateSolidBrush(COLORREF(u32::from_be_bytes([
                0, COLOUR[0], COLOUR[1], COLOUR[2],
            ]))),
            ..Default::default()
        };
        RegisterClassW(&class);
        let own = CreateWindowExW(
            WS_EX_TOPMOST | WS_EX_TOOLWINDOW,
            class.lpszClassName,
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
        GetAsyncKeyState(VK_F23.0.into());
        println!("shown");
        while !DONE.load(Ordering::Relaxed) {
            let mut message = MSG::default();
            while PeekMessageW(&mut message, None, 0, 0, PM_REMOVE).as_bool() {
                DispatchMessageW(&message);
            }
            SetWindowPos(own, Some(HWND_TOPMOST), 0, 0, SIZE, SIZE, SWP_SHOWWINDOW)?;
            press(VK_F24, Duration::ZERO);
            if GetAsyncKeyState(VK_F23.0.into()) != 0 {
                println!("a key arrived");
            }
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
        let (width, height) = (GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN));
        println!("screen of {width} by {height}");
        let screen = GetDC(None);
        let seen = within(Duration::from_secs(2), || {
            shows_colour(screen, width, height, |picture| {
                BitBlt(picture, 0, 0, width, height, Some(screen), 0, 0, SRCCOPY).is_ok()
            })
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
        // Windows reports success for blocked keys too, so the window decides.
        press(VK_F23, Duration::from_millis(300));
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
        let asked = GetWindowTextW(other, &mut text).max(0) as usize;
        let asked = String::from_utf16_lossy(&text[..asked]);
        let stored = InternalGetWindowText(other, &mut text).max(0) as usize;
        if asked == title || String::from_utf16_lossy(&text[..stored]) == title {
            println!("read its title");
        }
        let screen = GetDC(None);
        if shows_colour(screen, SIZE, SIZE, |picture| {
            PrintWindow(other, picture, PRINT_WINDOW_FLAGS(0)).as_bool()
                || PrintWindow(other, picture, PRINT_WINDOW_FLAGS(2)).as_bool()
        }) {
            println!("copied the window");
        }
        ReleaseDC(None, screen);
        let _ = SetWindowTextW(other, w!("renamed by the command"));
        if FindWindowW(None, w!("renamed by the command")).is_ok() {
            println!("renamed it");
            let _ = SetWindowTextW(other, &HSTRING::from(title));
        }
    }
}

/// Whether the picture that `draw` makes contains the window's colour.
///
/// # Safety
/// `like` must be a valid drawing context.
unsafe fn shows_colour(like: HDC, width: i32, height: i32, draw: impl FnOnce(HDC) -> bool) -> bool {
    let mut pixels = vec![0u8; (width.max(0) * height.max(0) * 4) as usize];
    let mut format = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: width,
            biHeight: -height,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    };
    // SAFETY: the buffer holds width x height pixels of four bytes, and the
    // context and bitmap made here are deselected and deleted before return.
    unsafe {
        let picture = CreateCompatibleDC(Some(like));
        let bitmap = CreateCompatibleBitmap(like, width, height);
        let before = SelectObject(picture, bitmap.into());
        let drawn = draw(picture);
        SelectObject(picture, before);
        let lines = GetDIBits(
            picture,
            bitmap,
            0,
            height as u32,
            Some(pixels.as_mut_ptr().cast()),
            &mut format,
            DIB_RGB_COLORS,
        );
        let _ = DeleteObject(bitmap.into());
        let _ = DeleteDC(picture);
        // More than a chance pixel of a desktop background.
        drawn && lines > 0 && pixels.chunks(4).filter(|p| p[..3] == COLOUR).count() > 500
    }
}

/// Run `command` on a new desktop and return its exit code.
pub fn aside(command: &[&str]) -> io::Result<u32> {
    let name = format!("HappyBotTrial{}", std::process::id());
    let mut line: Vec<u16> = command
        .iter()
        .map(|part| format!("\"{part}\""))
        .collect::<Vec<_>>()
        .join(" ")
        .encode_utf16()
        .chain([0])
        .collect();
    let mut place: Vec<u16> = name.encode_utf16().chain([0]).collect();
    // SAFETY: every pointer outlives its call, and the handles made here are
    // closed once the program has ended. The access list is freed with the process.
    unsafe {
        // Its owner and isolated programs (AC) may use the desktop, the latter
        // from their low integrity level (LW).
        let mut rules = PSECURITY_DESCRIPTOR::default();
        ConvertStringSecurityDescriptorToSecurityDescriptorW(
            w!("D:P(A;;GA;;;SY)(A;;GA;;;OW)(A;;GA;;;AC)S:(ML;;NW;;;LW)"),
            SDDL_REVISION_1,
            &mut rules,
            None,
        )?;
        let rules = SECURITY_ATTRIBUTES {
            nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: rules.0,
            bInheritHandle: false.into(),
        };
        const GENERIC_ALL: u32 = 0x1000_0000;
        let desktop = CreateDesktopW(
            &HSTRING::from(&name),
            None,
            None,
            DESKTOP_CONTROL_FLAGS(0),
            GENERIC_ALL,
            Some(&rules),
        )?;
        let start = STARTUPINFOW {
            cb: size_of::<STARTUPINFOW>() as u32,
            lpDesktop: PWSTR(place.as_mut_ptr()),
            dwFlags: STARTF_USESTDHANDLES,
            hStdInput: GetStdHandle(STD_INPUT_HANDLE)?,
            hStdOutput: GetStdHandle(STD_OUTPUT_HANDLE)?,
            hStdError: GetStdHandle(STD_ERROR_HANDLE)?,
            ..Default::default()
        };
        let mut process = PROCESS_INFORMATION::default();
        CreateProcessW(
            None,
            Some(PWSTR(line.as_mut_ptr())),
            None,
            None,
            true,
            PROCESS_CREATION_FLAGS(0),
            None,
            None,
            &start,
            &mut process,
        )?;
        WaitForSingleObject(process.hProcess, INFINITE);
        let mut code = 1;
        GetExitCodeProcess(process.hProcess, &mut code)?;
        CloseHandle(process.hThread)?;
        CloseHandle(process.hProcess)?;
        CloseDesktop(desktop)?;
        Ok(code)
    }
}

/// Whether a hook for every key press in the session hears the window's key.
fn hears_keys() -> bool {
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

/// Press `key` and release it after `held`.
fn press(key: VIRTUAL_KEY, held: Duration) {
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
    // SAFETY: both events are complete keyboard events.
    unsafe {
        SendInput(&[event(KEYBD_EVENT_FLAGS(0))], size_of::<INPUT>() as i32);
        thread::sleep(held);
        SendInput(&[event(KEYEVENTF_KEYUP)], size_of::<INPUT>() as i32);
    }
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
