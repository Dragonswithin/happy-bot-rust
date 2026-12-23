//! A real window for the tests of this folder, on a thread that answers for it.
use super::window::Id;
use std::{
    sync::{Mutex, mpsc},
    thread::{JoinHandle, sleep, spawn},
    time::Duration,
};
use windows::{
    Win32::{
        Foundation::{HWND, LPARAM, WPARAM},
        UI::WindowsAndMessaging::{
            CreateWindowExW, DispatchMessageW, IsWindow, MSG, PM_REMOVE, PeekMessageW,
            PostMessageW, TranslateMessage, WINDOW_EX_STYLE, WM_CLOSE, WS_OVERLAPPEDWINDOW,
            WS_VISIBLE,
        },
    },
    core::{HSTRING, w},
};

/// Held by every test that moves windows or changes a display.
pub(super) static DESK: Mutex<()> = Mutex::new(());

pub(super) struct Stage {
    pub id: Id,
    thread: Option<JoinHandle<()>>,
}
impl Stage {
    pub fn open(title: &str) -> Self {
        let title = HSTRING::from(title);
        let (send, opened) = mpsc::channel();
        let thread = spawn(move || {
            // SAFETY: the window belongs to this thread, which handles its
            // messages until it is gone.
            unsafe {
                let window = CreateWindowExW(
                    WINDOW_EX_STYLE::default(),
                    w!("STATIC"),
                    &title,
                    WS_OVERLAPPEDWINDOW | WS_VISIBLE,
                    120,
                    90,
                    520,
                    380,
                    None,
                    None,
                    None,
                    None,
                )
                .unwrap();
                send.send(window.0 as Id).unwrap();
                let mut message = MSG::default();
                while IsWindow(Some(window)).as_bool() {
                    while PeekMessageW(&mut message, None, 0, 0, PM_REMOVE).as_bool() {
                        let _ = TranslateMessage(&message);
                        DispatchMessageW(&message);
                    }
                    sleep(Duration::from_millis(5));
                }
            }
        });
        Self {
            id: opened.recv().unwrap(),
            thread: Some(thread),
        }
    }
    pub fn window(&self) -> HWND {
        HWND(self.id as *mut _)
    }
}
impl Drop for Stage {
    fn drop(&mut self) {
        // SAFETY: a plain call. The window may be closed already.
        let _ = unsafe { PostMessageW(Some(self.window()), WM_CLOSE, WPARAM(0), LPARAM(0)) };
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}
