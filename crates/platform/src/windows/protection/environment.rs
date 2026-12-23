//! The variables an isolated program gets.
//!
//! They come fresh from the user's profile, so a program that was installed
//! after Happy Bot started is on the `PATH`. Only the names that Windows itself
//! sets are passed on: people keep keys for online services in variables of
//! their own. Nothing of this process gets through.
use super::{Rules, system_folder};
use std::io;
use windows::Win32::{
    Foundation::{CloseHandle, HANDLE},
    Security::TOKEN_QUERY,
    System::{
        Environment::{CreateEnvironmentBlock, DestroyEnvironmentBlock},
        Threading::{GetCurrentProcess, OpenProcessToken},
    },
};

const KEPT: &[&str] = &[
    "ALLUSERSPROFILE",
    "APPDATA",
    "CommonProgramFiles",
    "CommonProgramFiles(x86)",
    "CommonProgramW6432",
    "COMPUTERNAME",
    "ComSpec",
    "DriverData",
    "HOMEDRIVE",
    "HOMEPATH",
    "LOCALAPPDATA",
    "NUMBER_OF_PROCESSORS",
    "OS",
    "PATH",
    "PATHEXT",
    "PROCESSOR_ARCHITECTURE",
    "PROCESSOR_IDENTIFIER",
    "PROCESSOR_LEVEL",
    "PROCESSOR_REVISION",
    "ProgramData",
    "ProgramFiles",
    "ProgramFiles(x86)",
    "ProgramW6432",
    "PUBLIC",
    "SystemDrive",
    "SystemRoot",
    "USERDOMAIN",
    "USERNAME",
    "USERPROFILE",
    "windir",
];

/// The variables under `rules`, whose own ones win.
pub(super) fn variables(rules: &Rules) -> io::Result<Vec<(String, String)>> {
    let mut all: Vec<_> = profile()?
        .into_iter()
        .filter(|(name, _)| KEPT.iter().any(|kept| kept.eq_ignore_ascii_case(name)))
        .collect();
    let mut set = |name: &str, value: &str| {
        all.retain(|(other, _)| !other.eq_ignore_ascii_case(name));
        all.push((name.to_owned(), value.to_owned()));
    };
    let temporary = super::starter::text(&rules.temporary)?;
    set("TEMP", &temporary);
    set("TMP", &temporary);
    // PowerShell's own modules only. One in the user's folder could take the
    // name of a command that runs without a question.
    set(
        "PSModulePath",
        &format!("{}\\WindowsPowerShell\\v1.0\\Modules", system_folder()?),
    );
    for (name, value) in &rules.variables {
        if name.is_empty() || name.contains(['=', '\0']) || value.contains('\0') {
            return Err(io::Error::other(format!("The variable {name} is invalid.")));
        }
        set(name, value);
    }
    Ok(all)
}
/// The folders in which an isolated program looks for others.
pub(super) fn path() -> io::Result<String> {
    Ok(profile()?
        .into_iter()
        .find(|(name, _)| name.eq_ignore_ascii_case("PATH"))
        .map(|(_, value)| value)
        .unwrap_or_default())
}
/// The variables a new session of this user would have.
fn profile() -> io::Result<Vec<(String, String)>> {
    // SAFETY: the block is a list of strings, each ended by a zero and the list
    // by an empty one. It is read to that end and freed once.
    unsafe {
        let mut token = HANDLE::default();
        OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token)?;
        let mut block = std::ptr::null_mut();
        let made = CreateEnvironmentBlock(&mut block, Some(token), false);
        let _ = CloseHandle(token);
        made?;
        let mut found = Vec::new();
        let mut at = block.cast::<u16>().cast_const();
        while *at != 0 {
            let length = (0..).take_while(|i| *at.add(*i) != 0).count();
            let entry = String::from_utf16_lossy(std::slice::from_raw_parts(at, length));
            if let Some((name, value)) = entry.split_once('=') {
                found.push((name.to_owned(), value.to_owned()));
            }
            at = at.add(length + 1);
        }
        let _ = DestroyEnvironmentBlock(block);
        Ok(found)
    }
}
