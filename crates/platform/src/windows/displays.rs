//! The displays of this computer: where they are, and their resolution and rotation.
//!
//! A display is named the way Windows numbers it, `DISPLAY1`, and also carries the
//! name of the monitor. Positions are in pixels of the whole desktop, whatever the
//! scale is. `change` asks Windows to check a mode before it is used. There is no
//! documented way to set the scale, so it is not here. `outputs` turns displays on
//! and off. The calls return quickly, but `change` waits for the monitor.
use std::{collections::BTreeMap, io, mem::size_of};
use windows::{
    Win32::{
        Devices::Display::{
            DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME, DISPLAYCONFIG_DEVICE_INFO_GET_TARGET_NAME,
            DISPLAYCONFIG_DEVICE_INFO_HEADER, DISPLAYCONFIG_DEVICE_INFO_TYPE,
            DISPLAYCONFIG_MODE_INFO, DISPLAYCONFIG_PATH_INFO, DISPLAYCONFIG_SOURCE_DEVICE_NAME,
            DISPLAYCONFIG_TARGET_DEVICE_NAME, DisplayConfigGetDeviceInfo,
            GetDisplayConfigBufferSizes, QDC_ONLY_ACTIVE_PATHS, QUERY_DISPLAY_CONFIG_FLAGS,
            QueryDisplayConfig,
        },
        Foundation::{ERROR_INSUFFICIENT_BUFFER, ERROR_SUCCESS, LPARAM, LUID, RECT, WIN32_ERROR},
        Graphics::Gdi::{
            CDS_TEST, CDS_TYPE, CDS_UPDATEREGISTRY, ChangeDisplaySettingsExW,
            DEVMODE_DISPLAY_ORIENTATION, DEVMODEW, DISP_CHANGE_SUCCESSFUL, DM_DISPLAYFREQUENCY,
            DM_DISPLAYORIENTATION, DM_PELSHEIGHT, DM_PELSWIDTH, ENUM_CURRENT_SETTINGS,
            ENUM_DISPLAY_SETTINGS_FLAGS, ENUM_DISPLAY_SETTINGS_MODE, EnumDisplayMonitors,
            EnumDisplaySettingsExW, GetMonitorInfoW, HDC, HMONITOR, MONITORINFO, MONITORINFOEXW,
        },
        UI::HiDpi::{
            DPI_AWARENESS_CONTEXT, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, GetDpiForMonitor,
            MDT_EFFECTIVE_DPI, SetThreadDpiAwarenessContext,
        },
        UI::WindowsAndMessaging::MONITORINFOF_PRIMARY,
    },
    core::{BOOL, HSTRING},
};

/// A rectangle in pixels of the desktop. The primary display begins at 0, 0.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Frame {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}
impl From<RECT> for Frame {
    fn from(r: RECT) -> Self {
        Self {
            x: r.left,
            y: r.top,
            width: r.right - r.left,
            height: r.bottom - r.top,
        }
    }
}
/// A size in pixels, as the picture lies now, and the pictures in a second.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Mode {
    pub width: u32,
    pub height: u32,
    pub refresh: u32,
}
/// How the picture is turned, by the names that Settings uses.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u32)]
pub enum Turn {
    Landscape = 0,
    Portrait = 1,
    LandscapeFlipped = 2,
    PortraitFlipped = 3,
}
impl Turn {
    fn upright(self) -> bool {
        matches!(self, Self::Portrait | Self::PortraitFlipped)
    }
}
#[derive(Clone, Debug)]
pub struct Display {
    /// Such as `DISPLAY1`.
    pub name: String,
    /// What the monitor calls itself. Empty when it does not say. Displays that
    /// show the same picture are one, with the names of both.
    pub monitor: String,
    pub primary: bool,
    pub mode: Mode,
    pub turn: Turn,
    /// 1.25 for 125 %.
    pub scale: f64,
    pub whole: Frame,
    /// What the taskbar leaves free.
    pub area: Frame,
}

/// Lets this thread see real pixels. Windows otherwise pretends that every
/// display has the scale 100 % to programs that do not say they can handle more.
pub(super) struct Pixels(DPI_AWARENESS_CONTEXT);
impl Pixels {
    pub(super) fn exact() -> Self {
        // SAFETY: a plain call. The former value is put back in `drop`.
        Self(unsafe { SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) })
    }
}
impl Drop for Pixels {
    fn drop(&mut self) {
        // SAFETY: the value came from the same call on this thread.
        unsafe { SetThreadDpiAwarenessContext(self.0) };
    }
}

/// The displays that show the desktop, the primary one first.
pub fn list() -> Vec<Display> {
    let _pixels = Pixels::exact();
    let names = monitors();
    let mut found: Vec<Display> = handles()
        .into_iter()
        .filter_map(|handle| {
            let (device, info) = about(handle)?;
            let settings = settings(&device, ENUM_CURRENT_SETTINGS)?;
            let (mut across, mut down) = (96, 96);
            // SAFETY: both numbers are valid for writing. Without an answer they
            // keep the value for 100 %.
            let _ = unsafe { GetDpiForMonitor(handle, MDT_EFFECTIVE_DPI, &mut across, &mut down) };
            Some(Display {
                name: short(&device).to_owned(),
                monitor: names.get(&device).cloned().unwrap_or_default(),
                primary: info.dwFlags & MONITORINFOF_PRIMARY != 0,
                mode: mode(&settings),
                turn: turn(&settings),
                scale: f64::from(across) / 96.0,
                whole: info.rcMonitor.into(),
                area: info.rcWork.into(),
            })
        })
        .collect();
    found.sort_by_key(|d| (!d.primary, d.whole.x, d.whole.y));
    found
}
/// The modes a display offers, as its picture lies now.
pub fn modes(name: &str) -> Vec<Mode> {
    let device = long(name);
    let mut found: Vec<Mode> = (0..)
        .map_while(|i| settings(&device, ENUM_DISPLAY_SETTINGS_MODE(i)))
        .map(|settings| mode(&settings))
        .collect();
    found.sort();
    found.dedup();
    found
}
/// Give a display one of its `modes`, or turn its picture. What is not given
/// stays. Windows keeps the change for the next start.
pub fn change(name: &str, mode: Option<Mode>, turned: Option<Turn>) -> io::Result<()> {
    let device = long(name);
    let mut wanted =
        settings(&device, ENUM_CURRENT_SETTINGS).ok_or(io::Error::from(io::ErrorKind::NotFound))?;
    if let Some(mode) = mode {
        wanted.dmPelsWidth = mode.width;
        wanted.dmPelsHeight = mode.height;
        wanted.dmDisplayFrequency = mode.refresh;
    }
    if let Some(turned) = turned {
        if turned.upright() != turn(&wanted).upright() {
            (wanted.dmPelsWidth, wanted.dmPelsHeight) = (wanted.dmPelsHeight, wanted.dmPelsWidth);
        }
        wanted.Anonymous1.Anonymous2.dmDisplayOrientation =
            DEVMODE_DISPLAY_ORIENTATION(turned as u32);
    }
    wanted.dmFields = DM_PELSWIDTH | DM_PELSHEIGHT | DM_DISPLAYFREQUENCY | DM_DISPLAYORIENTATION;
    let ask = |how: CDS_TYPE| {
        // SAFETY: the text and the settings outlive the call.
        let answer = unsafe {
            ChangeDisplaySettingsExW(&HSTRING::from(&device), Some(&wanted), None, how, None)
        };
        if answer == DISP_CHANGE_SUCCESSFUL {
            Ok(())
        } else {
            Err(io::Error::other(format!("Windows answered {}", answer.0)))
        }
    };
    ask(CDS_TEST)?;
    ask(CDS_UPDATEREGISTRY)
}

/// The device name and the measures of a display.
pub(super) fn about(handle: HMONITOR) -> Option<(String, MONITORINFO)> {
    let mut info = MONITORINFOEXW::default();
    info.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
    // SAFETY: the structure carries its size, which tells Windows that it has room
    // for the name after the part that the call names.
    unsafe { GetMonitorInfoW(handle, (&raw mut info).cast()) }
        .as_bool()
        .then(|| (until_zero(&info.szDevice), info.monitorInfo))
}
/// `DISPLAY1` for `\\.\DISPLAY1`.
pub(super) fn short(device: &str) -> &str {
    device.strip_prefix(r"\\.\").unwrap_or(device)
}
fn long(name: &str) -> String {
    format!(r"\\.\{}", short(name))
}
fn handles() -> Vec<HMONITOR> {
    unsafe extern "system" fn add(monitor: HMONITOR, _: HDC, _: *mut RECT, all: LPARAM) -> BOOL {
        // SAFETY: `all` is the list below, which outlives the calls.
        unsafe { (*(all.0 as *mut Vec<HMONITOR>)).push(monitor) };
        true.into()
    }
    let mut all: Vec<HMONITOR> = Vec::new();
    // SAFETY: `add` is only called before this returns.
    let _ = unsafe { EnumDisplayMonitors(None, None, Some(add), LPARAM(&raw mut all as isize)) };
    all
}
fn settings(device: &str, which: ENUM_DISPLAY_SETTINGS_MODE) -> Option<DEVMODEW> {
    let mut settings = DEVMODEW {
        dmSize: size_of::<DEVMODEW>() as u16,
        ..DEVMODEW::default()
    };
    // SAFETY: the structure carries its size, and the text outlives the call.
    unsafe {
        EnumDisplaySettingsExW(
            &HSTRING::from(device),
            which,
            &mut settings,
            ENUM_DISPLAY_SETTINGS_FLAGS(0),
        )
    }
    .as_bool()
    .then_some(settings)
}
fn mode(settings: &DEVMODEW) -> Mode {
    Mode {
        width: settings.dmPelsWidth,
        height: settings.dmPelsHeight,
        refresh: settings.dmDisplayFrequency,
    }
}
fn turn(settings: &DEVMODEW) -> Turn {
    // SAFETY: for a display Windows fills this part of the union.
    match unsafe { settings.Anonymous1.Anonymous2.dmDisplayOrientation }.0 {
        1 => Turn::Portrait,
        2 => Turn::LandscapeFlipped,
        3 => Turn::PortraitFlipped,
        _ => Turn::Landscape,
    }
}

/// The connections from the desktop to the active monitors.
pub(super) fn paths() -> Vec<DISPLAYCONFIG_PATH_INFO> {
    configuration(QDC_ONLY_ACTIVE_PATHS)
        .map(|(paths, _)| paths)
        .unwrap_or_default()
}
/// The connections that Windows knows, and the modes that they point at.
pub(super) fn configuration(
    which: QUERY_DISPLAY_CONFIG_FLAGS,
) -> io::Result<(Vec<DISPLAYCONFIG_PATH_INFO>, Vec<DISPLAYCONFIG_MODE_INFO>)> {
    let done = |code: WIN32_ERROR| match code {
        ERROR_SUCCESS => Ok(()),
        code => Err(io::Error::from_raw_os_error(code.0 as i32)),
    };
    loop {
        let (mut paths, mut modes) = (0, 0);
        // SAFETY: both counts are valid for writing.
        done(unsafe { GetDisplayConfigBufferSizes(which, &mut paths, &mut modes) })?;
        let mut path = vec![Default::default(); paths as usize];
        let mut mode = vec![Default::default(); modes as usize];
        // SAFETY: the counts are the lengths of the two lists.
        let read = unsafe {
            QueryDisplayConfig(
                which,
                &mut paths,
                path.as_mut_ptr(),
                &mut modes,
                mode.as_mut_ptr(),
                None,
            )
        };
        // A monitor came in between.
        if read == ERROR_INSUFFICIENT_BUFFER {
            continue;
        }
        done(read)?;
        path.truncate(paths as usize);
        mode.truncate(modes as usize);
        return Ok((path, mode));
    }
}
/// The device that a connection shows, such as `\\.\DISPLAY1`.
pub(super) fn source(path: &DISPLAYCONFIG_PATH_INFO) -> Option<String> {
    let mut source = DISPLAYCONFIG_SOURCE_DEVICE_NAME {
        header: question::<DISPLAYCONFIG_SOURCE_DEVICE_NAME>(
            DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME,
            path.sourceInfo.adapterId,
            path.sourceInfo.id,
        ),
        ..Default::default()
    };
    // SAFETY: the header is the first part of `source` and carries its size.
    (unsafe { DisplayConfigGetDeviceInfo(&raw mut source.header) } == 0)
        .then(|| until_zero(&source.viewGdiDeviceName))
}
fn question<T>(
    what: DISPLAYCONFIG_DEVICE_INFO_TYPE,
    adapter: LUID,
    id: u32,
) -> DISPLAYCONFIG_DEVICE_INFO_HEADER {
    DISPLAYCONFIG_DEVICE_INFO_HEADER {
        r#type: what,
        size: size_of::<T>() as u32,
        adapterId: adapter,
        id,
    }
}
/// What the monitor at the end of a connection says about itself.
pub(super) fn monitor(path: &DISPLAYCONFIG_PATH_INFO) -> Option<DISPLAYCONFIG_TARGET_DEVICE_NAME> {
    let mut name = DISPLAYCONFIG_TARGET_DEVICE_NAME {
        header: question::<DISPLAYCONFIG_TARGET_DEVICE_NAME>(
            DISPLAYCONFIG_DEVICE_INFO_GET_TARGET_NAME,
            path.targetInfo.adapterId,
            path.targetInfo.id,
        ),
        ..Default::default()
    };
    // SAFETY: the header is the first part of `name` and carries its size.
    (unsafe { DisplayConfigGetDeviceInfo(&raw mut name.header) } == 0).then_some(name)
}
/// The names of the monitors by the device that they show.
fn monitors() -> BTreeMap<String, String> {
    let mut found: BTreeMap<String, String> = BTreeMap::new();
    for path in paths() {
        let name = monitor(&path).map(|m| until_zero(&m.monitorFriendlyDeviceName));
        if let (Some(device), Some(name)) = (source(&path), name.filter(|name| !name.is_empty())) {
            let all = found.entry(device).or_default();
            if !all.is_empty() {
                all.push_str(" and ");
            }
            all.push_str(&name);
        }
    }
    found
}
pub(super) fn until_zero(text: &[u16]) -> String {
    let end = text.iter().position(|c| *c == 0).unwrap_or(text.len());
    String::from_utf16_lossy(&text[..end]).trim().to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::windows::stage::DESK;

    fn first() -> Display {
        let all = list();
        assert!(!all.is_empty(), "this computer has no display");
        all[0].clone()
    }

    #[test]
    fn displays_are_measured() {
        let _desk = DESK.lock().unwrap_or_else(|e| e.into_inner());
        let all = list();
        println!("{all:#?}");
        let first = &all[0];
        assert!(first.primary && all.iter().filter(|d| d.primary).count() == 1);
        assert!(first.name.starts_with("DISPLAY"), "{first:?}");
        assert_eq!((first.whole.x, first.whole.y), (0, 0));
        let size = (first.whole.width as u32, first.whole.height as u32);
        assert_eq!(size, (first.mode.width, first.mode.height));
        assert!(first.area.width > 0 && first.area.height <= first.whole.height);
        assert!((1.0..=5.0).contains(&first.scale), "{first:?}");
        assert!(modes(&first.name).contains(&first.mode));
        assert!(modes("DISPLAY99").is_empty());
        let no = change("DISPLAY99", None, None).unwrap_err();
        assert_eq!(no.kind(), io::ErrorKind::NotFound);
    }

    #[test]
    fn the_resolution_is_changed_and_put_back() {
        let _desk = DESK.lock().unwrap_or_else(|e| e.into_inner());
        let before = first();
        let all = modes(&before.name);
        println!("{all:?}");
        let odd = Mode {
            width: 1234,
            height: 567,
            refresh: 60,
        };
        assert!(change(&before.name, Some(odd), None).is_err());
        assert_eq!(first().mode, before.mode);
        let other = all.iter().rev().find(|m| {
            m.width >= 800 && (m.width, m.height) != (before.mode.width, before.mode.height)
        });
        let Some(&other) = other else {
            println!("NOT CHECKED: this display has one resolution only.");
            return;
        };
        change(&before.name, Some(other), None).unwrap();
        let there = first();
        change(&before.name, Some(before.mode), None).unwrap();
        assert_eq!(there.mode, other);
        assert_eq!(there.whole.width as u32, other.width);
        assert_eq!(first().mode, before.mode);
    }

    #[test]
    fn the_picture_is_turned_and_put_back() {
        let _desk = DESK.lock().unwrap_or_else(|e| e.into_inner());
        let before = first();
        let turned = change(&before.name, None, Some(Turn::Portrait));
        let there = first();
        if turned.is_err() {
            assert_eq!((there.mode, there.turn), (before.mode, before.turn));
            println!("NOT CHECKED: this display cannot turn its picture ({turned:?}).");
            return;
        }
        change(&before.name, None, Some(before.turn)).unwrap();
        assert_eq!(there.turn, Turn::Portrait);
        let size = (there.mode.width, there.mode.height);
        assert_eq!(size, (before.mode.height, before.mode.width));
        let after = first();
        assert_eq!((after.mode, after.turn), (before.mode, before.turn));
    }
}
