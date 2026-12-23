//! What is connected to this computer right now, and changes in a folder.
//!
//! The daemon looks here again and again to start routines, as systemd, UPower
//! and BlueZ tell it on Linux. Each function answers one question from what
//! Windows already knows: nothing is searched for, no network drive is asked,
//! and what cannot be read is left out. Everything but `Changes` blocks for a
//! moment.
use super::{
    com::Apartment,
    disk::wide,
    displays::{self, until_zero},
    power::{self, Charge},
};
use std::{collections::BTreeMap, io, path::Path};
use windows::{
    Win32::{
        Devices::Bluetooth::{
            BLUETOOTH_DEVICE_INFO, BLUETOOTH_DEVICE_SEARCH_PARAMS, BluetoothFindDeviceClose,
            BluetoothFindFirstDevice, BluetoothFindNextDevice,
        },
        Foundation::{HANDLE, WAIT_OBJECT_0},
        Networking::NetworkListManager::{
            INetworkListManager, NLM_ENUM_NETWORK_CONNECTED, NetworkListManager,
        },
        Storage::FileSystem::{
            FILE_NOTIFY_CHANGE_DIR_NAME, FILE_NOTIFY_CHANGE_FILE_NAME,
            FILE_NOTIFY_CHANGE_LAST_WRITE, FILE_NOTIFY_CHANGE_SIZE, FindCloseChangeNotification,
            FindFirstChangeNotificationW, FindNextChangeNotification, GetDriveTypeW,
            GetLogicalDrives,
        },
        System::{
            Com::{CLSCTX_ALL, CoCreateInstance},
            RemoteDesktop::{
                WTS_CURRENT_SESSION, WTSFreeMemory, WTSINFOW, WTSQuerySessionInformationW,
                WTSSessionInfo,
            },
            Threading::WaitForSingleObject,
        },
    },
    core::{HSTRING, PCWSTR, PWSTR},
};

/// The active monitors: an address that stays the same, and the maker's name.
pub fn displays() -> BTreeMap<String, String> {
    displays::paths()
        .iter()
        .filter_map(displays::monitor)
        .map(|name| {
            (
                until_zero(&name.monitorDevicePath),
                until_zero(&name.monitorFriendlyDeviceName),
            )
        })
        .collect()
}
/// The labels of the drives that are in this computer or plugged into it.
pub fn drives() -> Vec<String> {
    const REMOVABLE: u32 = 2;
    const FIXED: u32 = 3;
    // SAFETY: the call has no arguments.
    let letters = unsafe { GetLogicalDrives() };
    (0..26u8)
        .filter(|place| letters & (1 << place) != 0)
        .map(|place| format!(r"{}:\", (b'A' + place) as char))
        .filter(|root| {
            // SAFETY: the text outlives the call.
            let kind = unsafe { GetDriveTypeW(&HSTRING::from(root)) };
            matches!(kind, REMOVABLE | FIXED)
        })
        .filter_map(|root| super::usage::volume(Path::new(&root)).ok())
        .map(|volume| volume.label)
        .filter(|label| !label.is_empty())
        .collect()
}
/// The names of the connected networks. For Wi-Fi this is the network's own.
pub fn networks() -> Vec<String> {
    let _com = Apartment::enter();
    let mut names = Vec::new();
    // SAFETY: COM is ready on this thread, and `one` has room for the one
    // network that each call may return.
    unsafe {
        let Ok(all) =
            CoCreateInstance::<_, INetworkListManager>(&NetworkListManager, None, CLSCTX_ALL)
                .and_then(|manager| manager.GetNetworks(NLM_ENUM_NETWORK_CONNECTED))
        else {
            return names;
        };
        loop {
            let mut one = [None];
            let mut count = 0;
            if all.Next(&mut one, Some(&mut count)).is_err() || count == 0 {
                return names;
            }
            if let Some(name) = one[0].take().and_then(|network| network.GetName().ok()) {
                names.push(String::from_utf16_lossy(&name));
            }
        }
    }
}
/// The names of the connected Bluetooth devices. Devices that only speak
/// Bluetooth Low Energy are not in this list.
pub fn bluetooth() -> Vec<String> {
    let search = BLUETOOTH_DEVICE_SEARCH_PARAMS {
        dwSize: size_of::<BLUETOOTH_DEVICE_SEARCH_PARAMS>() as u32,
        fReturnConnected: true.into(),
        ..Default::default()
    };
    let mut device = BLUETOOTH_DEVICE_INFO {
        dwSize: size_of::<BLUETOOTH_DEVICE_INFO>() as u32,
        ..Default::default()
    };
    let mut names = Vec::new();
    // SAFETY: both structures carry their size, and the search is closed once.
    unsafe {
        let Ok(found) = BluetoothFindFirstDevice(&search, &mut device) else {
            return names;
        };
        loop {
            if device.fConnected.as_bool() {
                names.push(until_zero(&device.szName));
            }
            if BluetoothFindNextDevice(found, &mut device).is_err() {
                break;
            }
        }
        let _ = BluetoothFindDeviceClose(found);
    }
    names
}
/// The charge in percent while the computer runs on its battery.
pub fn on_battery() -> Option<u8> {
    power::battery()
        .filter(|battery| battery.charge == Charge::Falling)
        .and_then(|battery| battery.percent)
}
/// When the user signed in, as a number that differs for every sign-in.
pub fn signed_in() -> Option<i64> {
    let mut data = PWSTR::null();
    let mut length = 0;
    // SAFETY: Windows fills `data` with a structure of `length` bytes, which is
    // read only when it is large enough and freed once.
    unsafe {
        WTSQuerySessionInformationW(
            None,
            WTS_CURRENT_SESSION,
            WTSSessionInfo,
            &mut data,
            &mut length,
        )
        .ok()?;
        let time = (length as usize >= size_of::<WTSINFOW>())
            .then(|| data.0.cast::<WTSINFOW>().read_unaligned().LogonTime);
        WTSFreeMemory(data.0.cast());
        time.filter(|time| *time != 0)
    }
}

/// Tells whether something was added, removed or written in a folder.
#[derive(Debug)]
pub struct Changes(HANDLE);
// SAFETY: the handle belongs to this value and may be used from any thread.
unsafe impl Send for Changes {}
impl Changes {
    /// Watch the folder itself, without the folders in it. The caller makes
    /// sure that the path is on this computer.
    pub fn of(folder: &Path) -> io::Result<Self> {
        let folder = wide(folder);
        // SAFETY: the path ends with a zero and outlives the call.
        let handle = unsafe {
            FindFirstChangeNotificationW(
                PCWSTR(folder.as_ptr()),
                false,
                FILE_NOTIFY_CHANGE_FILE_NAME
                    | FILE_NOTIFY_CHANGE_DIR_NAME
                    | FILE_NOTIFY_CHANGE_SIZE
                    | FILE_NOTIFY_CHANGE_LAST_WRITE,
            )?
        };
        Ok(Self(handle))
    }
    /// Whether anything changed since the last call. Does not wait.
    pub fn any(&self) -> io::Result<bool> {
        // SAFETY: the handle is open for as long as `self` lives.
        unsafe {
            if WaitForSingleObject(self.0, 0) != WAIT_OBJECT_0 {
                return Ok(false);
            }
            FindNextChangeNotification(self.0)?;
        }
        Ok(true)
    }
}
impl Drop for Changes {
    fn drop(&mut self) {
        // SAFETY: this value owns the handle and closes it once.
        let _ = unsafe { FindCloseChangeNotification(self.0) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{fs, thread::sleep, time::Duration};

    #[test]
    fn changes_in_a_folder_are_noticed_once() {
        let dir = tempfile::tempdir().unwrap();
        let changes = Changes::of(dir.path()).unwrap();
        assert!(!changes.any().unwrap());
        let noticed = || {
            (0..100).any(|_| {
                sleep(Duration::from_millis(20));
                changes.any().unwrap()
            })
        };
        let file = dir.path().join("a.txt");
        fs::write(&file, "one").unwrap();
        assert!(noticed());
        sleep(Duration::from_millis(200));
        while changes.any().unwrap() {}
        assert!(!changes.any().unwrap());
        fs::remove_file(&file).unwrap();
        assert!(noticed());
        assert!(Changes::of(&dir.path().join("none")).is_err());
    }
    /// What is connected differs between computers. The questions must be
    /// answered everywhere, also without a battery, a radio or a monitor.
    #[test]
    fn the_surroundings_can_be_read() {
        assert!(on_battery().is_none_or(|charge| charge <= 100));
        assert!(
            networks()
                .iter()
                .chain(&bluetooth())
                .all(|n| !n.contains('\0'))
        );
        assert!(displays().keys().all(|address| !address.is_empty()));
        let _ = drives();
        assert_eq!(signed_in(), signed_in());
        if std::env::var_os("WINEPREFIX").is_none() {
            assert!(signed_in().is_some());
        }
    }
}
