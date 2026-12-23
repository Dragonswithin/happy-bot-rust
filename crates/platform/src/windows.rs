//! Windows adapter for the session daemon and command line.
//!
//! `disk`, `process`, `session`, `launch` and `catalog` offer the same functions
//! as their Linux counterparts. `app` tells whether the app window runs and ends
//! it. `applications` lists the Start menu, `index` asks
//! Windows Search, `recent` reads the documents opened lately, `recycle` uses the
//! Recycle Bin, `usage` measures drives and folders, `origin` reads the mark of a
//! download, `documents` reads PDF files and pictures and `running` looks after
//! programs. `notice` shows notifications, `sound` plays a cue, `mixer` sets volumes
//! and `players` reaches what plays. `window` moves the windows of all programs,
//! `displays` sets resolutions, `outputs` turns displays on and off, `radios`
//! switches Wi-Fi and Bluetooth, `power` reads the battery and ends the session.
//! `surroundings` tells what is connected, and `com` holds what these share.
//! `protection` runs
//! commands inside Windows' isolation, in builds that offer them. The user is identified by the
//! security identifier (SID) of this process. `Native` reports no desktop
//! integration that could be controlled. Everything Happy Bot stores lies below
//! one folder, `%LOCALAPPDATA%\Happy Bot`, so one rule can keep programs out.
use super::*;
use ::windows::Win32::{
    Foundation::{CloseHandle, HANDLE},
    Security::{
        GetLengthSid, GetSidSubAuthority, GetSidSubAuthorityCount, GetTokenInformation, PSID,
        TOKEN_QUERY, TOKEN_USER, TokenUser,
    },
    System::{
        Com::CoTaskMemFree,
        SystemInformation::GetLocalTime,
        Threading::{GetCurrentProcess, OpenProcessToken},
    },
    UI::Shell::{
        FOLDERID_Desktop, FOLDERID_Documents, FOLDERID_Downloads, FOLDERID_Music,
        FOLDERID_Pictures, FOLDERID_Videos, KF_FLAG_DEFAULT, SHGetKnownFolderPath,
    },
};
use std::{mem::size_of, sync::OnceLock};
pub mod app;
pub mod applications;
pub(crate) mod catalog;
mod com;
pub mod disk;
pub mod displays;
pub mod documents;
mod index;
pub(crate) mod launch;
pub mod login;
pub mod mixer;
pub mod notice;
pub mod origin;
pub mod outputs;
pub mod players;
pub mod power;
pub mod process;
#[cfg(feature = "commands")]
pub mod protection;
pub mod radios;
pub mod reach;
pub mod recent;
pub mod recycle;
pub mod running;
mod session;
pub mod sound;
#[cfg(test)]
mod stage;
pub mod surroundings;
pub mod usage;
pub mod window;
pub use session::SessionDir;

/// The SID of the user who runs this process, in its binary form.
pub(crate) fn user_sid() -> io::Result<&'static [u8]> {
    static SID: OnceLock<Vec<u8>> = OnceLock::new();
    if let Some(sid) = SID.get() {
        return Ok(sid);
    }
    // SAFETY: this names the running process and needs no closing.
    let sid = owner(unsafe { GetCurrentProcess() })?;
    Ok(SID.get_or_init(|| sid))
}
/// The SID of the user for whom this process runs.
fn owner(process: HANDLE) -> io::Result<Vec<u8>> {
    // SAFETY: the buffer is aligned for TOKEN_USER and as large as Windows was
    // told. The SID lies inside it and is copied before it goes away.
    unsafe {
        let mut token = HANDLE::default();
        OpenProcessToken(process, TOKEN_QUERY, &mut token)?;
        let mut buffer = [0u64; 32];
        let mut length = 0;
        let result = GetTokenInformation(
            token,
            TokenUser,
            Some(buffer.as_mut_ptr().cast()),
            size_of::<[u64; 32]>() as u32,
            &mut length,
        );
        let _ = CloseHandle(token);
        result?;
        let sid = (*buffer.as_ptr().cast::<TOKEN_USER>()).User.Sid;
        let length = GetLengthSid(sid) as usize;
        Ok(std::slice::from_raw_parts(sid.0.cast::<u8>(), length).to_vec())
    }
}
/// The last part of the SID. It is unique among the accounts of one computer
/// and starts at 1000 for people. Zero when Windows does not say.
pub fn uid() -> u32 {
    let Ok(sid) = user_sid() else { return 0 };
    let sid = PSID(sid.as_ptr().cast_mut().cast());
    // SAFETY: a valid SID has at least one part, and the index is in range.
    unsafe {
        let parts = *GetSidSubAuthorityCount(sid);
        *GetSidSubAuthority(sid, u32::from(parts.saturating_sub(1)))
    }
}
pub fn default_port() -> u16 {
    port_for_uid(uid())
}
pub fn username() -> String {
    env::var("USERNAME").unwrap_or_default()
}

/// The folder of everything Happy Bot stores for this user.
pub fn storage_root() -> PathBuf {
    xdg("LOCALAPPDATA", &home().join(r"AppData\Local")).join("Happy Bot")
}
pub fn settings_dir() -> PathBuf {
    storage_root().join("Settings")
}
pub fn data_root() -> PathBuf {
    storage_root().join("Data")
}
pub fn runtime_root() -> PathBuf {
    storage_root().join("Session")
}
/// The folder of the lock that an update takes before it replaces programs.
pub fn update_lock_dir() -> Option<PathBuf> {
    Some(storage_root())
}

/// There is no broker for administrator actions on Windows.
pub fn broker() -> happy_bot_core::Broker {
    happy_bot_core::Broker {
        available: false,
        path: String::new(),
        group: String::new(),
        admin_group: false,
    }
}

pub struct Native;
impl DesktopPlatform for Native {
    fn installed_backend(&self, _: Capability) -> Option<&'static str> {
        None
    }
    fn folders(&self, overrides: &BTreeMap<String, String>) -> BTreeMap<String, String> {
        [
            ("Desktop", FOLDERID_Desktop),
            ("Documents", FOLDERID_Documents),
            ("Downloads", FOLDERID_Downloads),
            ("Pictures", FOLDERID_Pictures),
            ("Music", FOLDERID_Music),
            ("Videos", FOLDERID_Videos),
        ]
        .into_iter()
        .map(|(name, id)| {
            let path = overrides.get(name).cloned().unwrap_or_else(|| {
                // SAFETY: Windows allocates the string, which is copied and freed once.
                let known = unsafe {
                    SHGetKnownFolderPath(&id, KF_FLAG_DEFAULT, None)
                        .ok()
                        .and_then(|path| {
                            let text = path.to_string().ok();
                            CoTaskMemFree(Some(path.0.cast()));
                            text
                        })
                };
                known.unwrap_or_else(|| home().join(name).display().to_string())
            });
            (name.into(), path)
        })
        .collect()
    }
    fn terminals(&self) -> Vec<&'static str> {
        Vec::new()
    }
}

/// The calendar month here and now, as `2026-12`.
pub fn local_month() -> Option<String> {
    // SAFETY: the call takes no arguments and cannot fail.
    let now = unsafe { GetLocalTime() };
    Some(format!("{:04}-{:02}", now.wYear, now.wMonth))
}
