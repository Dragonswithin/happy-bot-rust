//! The app at login: this user's own list of programs that Windows starts.
//!
//! The entry is a value below the `Run` key of the user's registry and needs no
//! administrator rights. Settings > Apps > Startup keeps the user's own choice
//! in a second key. A program turned off there stays off, and this module never
//! changes that key. `state` tells the two apart so that the caller can say
//! where to turn it on again.
use std::{io, path::Path};
use windows::{
    Win32::{
        Foundation::{ERROR_FILE_NOT_FOUND, ERROR_MORE_DATA, ERROR_SUCCESS, WIN32_ERROR},
        System::Registry::{
            HKEY_CURRENT_USER, REG_SZ, RRF_RT_REG_BINARY, RRF_RT_REG_SZ, RegDeleteKeyValueW,
            RegGetValueW, RegSetKeyValueW,
        },
    },
    core::{PCWSTR, w},
};

const RUN: PCWSTR = w!(r"Software\Microsoft\Windows\CurrentVersion\Run");
const CHOICE: PCWSTR =
    w!(r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run");
const NAME: PCWSTR = w!("Happy Bot");

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Login {
    Off,
    On,
    /// The entry exists, but the user turned it off in the Windows settings.
    TurnedOff,
}

fn done(code: WIN32_ERROR) -> io::Result<()> {
    if code == ERROR_SUCCESS {
        return Ok(());
    }
    Err(io::Error::from_raw_os_error(code.0 as i32))
}

pub fn state() -> io::Result<Login> {
    // SAFETY: the names are constant strings, and no buffer is passed.
    let entry = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            RUN,
            NAME,
            RRF_RT_REG_SZ,
            None,
            None,
            None,
        )
    };
    if entry == ERROR_FILE_NOT_FOUND {
        return Ok(Login::Off);
    }
    done(entry)?;
    // An even first byte means on. Without a value the user has not chosen.
    let mut choice = [0u8; 12];
    let mut length = choice.len() as u32;
    // SAFETY: Windows writes at most `length` bytes, the size of the buffer.
    let found = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            CHOICE,
            NAME,
            RRF_RT_REG_BINARY,
            None,
            Some(choice.as_mut_ptr().cast()),
            Some(&mut length),
        )
    };
    if found == ERROR_FILE_NOT_FOUND {
        return Ok(Login::On);
    }
    if found != ERROR_MORE_DATA {
        done(found)?;
    }
    Ok(if choice[0] & 1 == 0 {
        Login::On
    } else {
        Login::TurnedOff
    })
}

/// Has Windows start `program` with one plain word as its argument.
pub fn enable(program: &Path, argument: &str) -> io::Result<()> {
    use std::os::windows::ffi::OsStrExt;
    // A Windows path cannot contain a quotation mark.
    let command: Vec<u16> = std::iter::once(u16::from(b'"'))
        .chain(program.as_os_str().encode_wide())
        .chain(format!("\" {argument}\0").encode_utf16())
        .collect();
    // SAFETY: the pointer and the length in bytes describe `command`.
    done(unsafe {
        RegSetKeyValueW(
            HKEY_CURRENT_USER,
            RUN,
            NAME,
            REG_SZ.0,
            Some(command.as_ptr().cast()),
            size_of_val(command.as_slice()) as u32,
        )
    })
}

pub fn disable() -> io::Result<()> {
    // SAFETY: the names are constant strings.
    match unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, RUN, NAME) } {
        ERROR_FILE_NOT_FOUND => Ok(()),
        code => done(code),
    }
}
