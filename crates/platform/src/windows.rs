//! Windows adapter for the session daemon and command line.
//!
//! `disk`, `process` and `session` offer the same functions as their Linux
//! counterparts. The user is identified by the security identifier (SID) of
//! this process. Desktop integrations are not written yet, so `Native` reports
//! every capability as unavailable. Everything Happy Bot stores lies below one
//! folder, `%LOCALAPPDATA%\Happy Bot`, so one rule can keep programs out.
use super::*;
use ::windows::Win32::{
    Foundation::{CloseHandle, HANDLE},
    Security::{
        GetLengthSid, GetSidSubAuthority, GetSidSubAuthorityCount, GetTokenInformation, PSID,
        TOKEN_QUERY, TOKEN_USER, TokenUser,
    },
    System::Threading::{GetCurrentProcess, OpenProcessToken},
};
use std::{io, mem::size_of, sync::OnceLock};
pub mod disk;
pub mod process;
mod session;
pub use session::SessionDir;

/// The SID of the user who runs this process, in its binary form.
pub(crate) fn user_sid() -> io::Result<&'static [u8]> {
    static SID: OnceLock<Vec<u8>> = OnceLock::new();
    if let Some(sid) = SID.get() {
        return Ok(sid);
    }
    // SAFETY: the buffer is aligned for TOKEN_USER and as large as Windows was
    // told. The SID lies inside it and is copied before it goes away.
    let sid = unsafe {
        let mut token = HANDLE::default();
        OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token)?;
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
        std::slice::from_raw_parts(sid.0.cast::<u8>(), GetLengthSid(sid) as usize).to_vec()
    };
    Ok(SID.get_or_init(|| sid))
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
fn storage_root() -> PathBuf {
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
    fn folders(&self, _: &BTreeMap<String, String>) -> BTreeMap<String, String> {
        BTreeMap::new()
    }
    fn terminals(&self) -> Vec<&'static str> {
        Vec::new()
    }
}
