//! Which of the connected monitors show the desktop, and turning them on and off.
//!
//! `displays` knows only those that are on, because Windows numbers no others. Here
//! every connected monitor is an output with a name that it keeps while it is off:
//! `OUTPUT1` and so on, in the order of the graphics cards and their sockets. The
//! names hold until a monitor is plugged in or out, or the computer restarts.
//!
//! `turn` hands Windows the complete new arrangement, which it checks before use and
//! remembers for this set of monitors, as Settings does. It never turns off the last
//! one. The primary display is the one at 0, 0, so the others move when it goes.
use super::displays::{configuration, monitor, short, source, until_zero};
use std::{io, thread::sleep, time::Duration};
use windows::Win32::{
    Devices::Display::{
        DISPLAYCONFIG_MODE_INFO, DISPLAYCONFIG_MODE_INFO_TYPE_SOURCE, DISPLAYCONFIG_PATH_INFO,
        QDC_ALL_PATHS, QDC_ONLY_ACTIVE_PATHS, SDC_ALLOW_CHANGES, SDC_APPLY, SDC_SAVE_TO_DATABASE,
        SDC_USE_SUPPLIED_DISPLAY_CONFIG, SDC_VALIDATE, SET_DISPLAY_CONFIG_FLAGS, SetDisplayConfig,
    },
    Foundation::LUID,
};

/// `DISPLAYCONFIG_PATH_ACTIVE` of wingdi.h.
const ACTIVE: u32 = 1;
/// `DISPLAYCONFIG_PATH_MODE_IDX_INVALID`: Windows chooses the mode.
const ANY: u32 = u32::MAX;

/// The socket of a graphics card, or its counterpart, a part of the desktop.
type Place = (i32, u32, u32);
fn place(adapter: LUID, id: u32) -> Place {
    (adapter.HighPart, adapter.LowPart, id)
}
fn target(path: &DISPLAYCONFIG_PATH_INFO) -> Place {
    place(path.targetInfo.adapterId, path.targetInfo.id)
}
fn origin(path: &DISPLAYCONFIG_PATH_INFO) -> Place {
    place(path.sourceInfo.adapterId, path.sourceInfo.id)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Output {
    /// Such as `OUTPUT2`.
    pub name: String,
    /// What the monitor calls itself. Empty when it does not say.
    pub monitor: String,
    /// Its name in `displays` while it is on. Monitors that show the same picture
    /// have the same one.
    pub display: Option<String>,
    place: Place,
}

/// The connected monitors, those that are off as well.
pub fn list() -> io::Result<Vec<Output>> {
    let (all, _) = configuration(QDC_ALL_PATHS)?;
    let (active, _) = configuration(QDC_ONLY_ACTIVE_PATHS)?;
    let mut connected: Vec<_> = all
        .iter()
        .filter(|path| path.targetInfo.targetAvailable.as_bool())
        .collect();
    connected.sort_by_key(|path| target(path));
    connected.dedup_by_key(|path| target(path));
    Ok(connected
        .into_iter()
        .enumerate()
        .map(|(i, path)| Output {
            name: format!("OUTPUT{}", i + 1),
            monitor: monitor(path)
                .map(|m| until_zero(&m.monitorFriendlyDeviceName))
                .unwrap_or_default(),
            display: active
                .iter()
                .find(|other| target(other) == target(path))
                .and_then(source)
                .map(|device| short(&device).to_owned()),
            place: target(path),
        })
        .collect())
}
/// Turn outputs of `list` on and off. Returns when Windows shows the new state.
pub fn turn(on: &[Output], off: &[Output]) -> io::Result<()> {
    let (mut paths, modes) = configuration(QDC_ONLY_ACTIVE_PATHS)?;
    paths.retain(|path| !off.iter().any(|o| o.place == target(path)));
    let (all, _) = configuration(QDC_ALL_PATHS)?;
    for output in on {
        if paths.iter().any(|path| target(path) == output.place) {
            continue;
        }
        // One part of the desktop on two monitors would show the same picture twice.
        let free = |path: &&DISPLAYCONFIG_PATH_INFO| {
            target(path) == output.place
                && path.targetInfo.targetAvailable.as_bool()
                && !paths.iter().any(|used| origin(used) == origin(path))
        };
        let mut path = *all.iter().find(free).ok_or_else(|| {
            io::Error::other(format!("the graphics card has no room for {}", output.name))
        })?;
        path.flags = ACTIVE;
        path.sourceInfo.Anonymous.modeInfoIdx = ANY;
        path.targetInfo.Anonymous.modeInfoIdx = ANY;
        paths.push(path);
    }
    if paths.is_empty() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "one display must stay on",
        ));
    }
    let modes = needed(&mut paths, &modes);
    let ask = |how: SET_DISPLAY_CONFIG_FLAGS| {
        let how = how | SDC_USE_SUPPLIED_DISPLAY_CONFIG | SDC_ALLOW_CHANGES;
        // SAFETY: both lists outlive the call, and the paths name places in `modes`.
        match unsafe { SetDisplayConfig(Some(&paths), Some(&modes), how) } {
            0 => Ok(()),
            code => Err(io::Error::from_raw_os_error(code)),
        }
    };
    ask(SDC_VALIDATE)?;
    ask(SDC_APPLY | SDC_SAVE_TO_DATABASE)?;
    let lit = |output: &Output, now: &[Output]| {
        now.iter()
            .any(|o| o.place == output.place && o.display.is_some())
    };
    for _ in 0..50 {
        let now = list()?;
        if on.iter().all(|o| lit(o, &now)) && !off.iter().any(|o| lit(o, &now)) {
            return Ok(());
        }
        sleep(Duration::from_millis(100));
    }
    Err(io::Error::other("the displays did not change"))
}
/// The modes that `paths` still use, with the paths pointing at their new places. One
/// part of the desktop is moved to 0, 0 when none is there any more.
fn needed(
    paths: &mut [DISPLAYCONFIG_PATH_INFO],
    modes: &[DISPLAYCONFIG_MODE_INFO],
) -> Vec<DISPLAYCONFIG_MODE_INFO> {
    let mut kept: Vec<DISPLAYCONFIG_MODE_INFO> = Vec::new();
    let mut from: Vec<u32> = Vec::new();
    let mut keep = |index: &mut u32| {
        let Some(mode) = modes.get(*index as usize) else {
            *index = ANY;
            return;
        };
        let there = from.iter().position(|old| old == index).unwrap_or_else(|| {
            kept.push(*mode);
            from.push(*index);
            from.len() - 1
        });
        *index = there as u32;
    };
    for path in paths {
        // SAFETY: without `QDC_VIRTUAL_MODE_AWARE` the unions hold these numbers.
        unsafe {
            keep(&mut path.sourceInfo.Anonymous.modeInfoIdx);
            keep(&mut path.targetInfo.Anonymous.modeInfoIdx);
        }
    }
    let mut spots: Vec<_> = kept
        .iter_mut()
        .filter(|mode| mode.infoType == DISPLAYCONFIG_MODE_INFO_TYPE_SOURCE)
        // SAFETY: the type says that the union holds the mode of a source.
        .map(|mode| unsafe { &mut mode.Anonymous.sourceMode.position })
        .collect();
    let first = spots
        .iter()
        .map(|p| (p.x, p.y))
        .min_by_key(|(x, y)| ((*x, *y) != (0, 0), *x, *y));
    if let Some((x, y)) = first {
        for spot in &mut spots {
            spot.x -= x;
            spot.y -= y;
        }
    }
    kept
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::windows::{displays, stage::DESK};

    #[test]
    fn a_display_is_turned_off_and_on() {
        let _desk = DESK.lock().unwrap_or_else(|e| e.into_inner());
        let before = list().unwrap();
        println!("{before:#?}");
        let lit: Vec<Output> = before
            .iter()
            .filter(|o| o.display.is_some())
            .cloned()
            .collect();
        assert!(!lit.is_empty());
        let no = turn(&[], &lit).unwrap_err();
        assert_eq!(no.kind(), io::ErrorKind::InvalidInput);
        assert_eq!(list().unwrap(), before);
        if lit.len() < 2 {
            println!("NOT CHECKED: this computer has one display only.");
            return;
        }
        let shown = displays::list();
        // Each in turn, so the primary one is among them.
        for output in &lit {
            turn(&[], std::slice::from_ref(output)).unwrap();
            let without = displays::list();
            let named = list().unwrap();
            turn(std::slice::from_ref(output), &[]).unwrap();
            assert_eq!(without.len(), shown.len() - 1);
            assert!(without[0].primary && (without[0].whole.x, without[0].whole.y) == (0, 0));
            let off = named.iter().find(|o| o.name == output.name).unwrap();
            assert_eq!(
                (off.display.as_ref(), &off.monitor),
                (None, &output.monitor)
            );
            let after = displays::list();
            println!("{after:#?}");
            assert_eq!(after.len(), shown.len());
        }
    }
}
