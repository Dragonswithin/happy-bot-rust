//! The battery, and what the buttons of the Start menu do: lock, sleep, sign out,
//! restart and shut down.
//!
//! `leave` asks and does not force: Windows lets a program with unsaved work stop
//! a restart. The daemon lets a person confirm what closes programs.
use super::process::Owned;
use std::{io, mem::size_of};
use windows::{
    Win32::{
        Foundation::{ERROR_NOT_ALL_ASSIGNED, GetLastError, HANDLE},
        Security::{
            AdjustTokenPrivileges, LUID_AND_ATTRIBUTES, LookupPrivilegeValueW,
            SE_PRIVILEGE_ENABLED, SE_SHUTDOWN_NAME, TOKEN_ADJUST_PRIVILEGES, TOKEN_PRIVILEGES,
            TOKEN_QUERY,
        },
        System::{
            Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS, SetSuspendState},
            Shutdown::{
                EWX_LOGOFF, EWX_POWEROFF, EWX_REBOOT, EXIT_WINDOWS_FLAGS, ExitWindowsEx,
                LockWorkStation, SHTDN_REASON_FLAG_PLANNED,
            },
            Threading::{GetCurrentProcess, OpenProcessToken},
        },
    },
    core::PCWSTR,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Charge {
    /// The computer runs on the battery.
    Falling,
    Rising,
    Full,
    /// Plugged in, but neither full nor charging.
    Resting,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Battery {
    pub percent: Option<u8>,
    pub charge: Charge,
}
/// The battery of a portable computer, or `None`.
pub fn battery() -> Option<Battery> {
    let mut status = SYSTEM_POWER_STATUS::default();
    // SAFETY: the structure is valid for writing.
    unsafe { GetSystemPowerStatus(&mut status) }.ok()?;
    interpret(&status)
}
fn interpret(status: &SYSTEM_POWER_STATUS) -> Option<Battery> {
    const CHARGING: u8 = 8;
    const NONE: u8 = 128;
    const UNKNOWN: u8 = 255;
    // "Unknown" has the bit for no battery as well.
    if status.BatteryFlag & NONE != 0 && status.BatteryFlag != UNKNOWN {
        return None;
    }
    let percent = Some(status.BatteryLifePercent).filter(|percent| *percent <= 100);
    let charge = if status.ACLineStatus == 0 {
        Charge::Falling
    } else if status.BatteryFlag != UNKNOWN && status.BatteryFlag & CHARGING != 0 {
        Charge::Rising
    } else if percent == Some(100) {
        Charge::Full
    } else {
        Charge::Resting
    };
    (percent.is_some() || charge == Charge::Falling).then_some(Battery { percent, charge })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Leave {
    Lock,
    Sleep,
    SignOut,
    Restart,
    ShutDown,
}
/// Returns as soon as Windows has accepted the request.
pub fn leave(how: Leave) -> io::Result<()> {
    let exit = |flags: EXIT_WINDOWS_FLAGS| {
        // SAFETY: a plain call.
        unsafe { ExitWindowsEx(flags, SHTDN_REASON_FLAG_PLANNED) }
    };
    match how {
        // SAFETY: a plain call.
        Leave::Lock => unsafe { LockWorkStation() }?,
        Leave::SignOut => exit(EWX_LOGOFF)?,
        Leave::Restart => {
            may_shut_down()?;
            exit(EWX_REBOOT)?;
        }
        Leave::ShutDown => {
            may_shut_down()?;
            exit(EWX_POWEROFF)?;
        }
        Leave::Sleep => {
            may_shut_down()?;
            // SAFETY: a plain call: sleep instead of hibernation, and wake timers
            // stay on. It returns after waking up.
            if unsafe { SetSuspendState(0, 0, 0) } == 0 {
                return Err(io::Error::last_os_error());
            }
        }
    }
    Ok(())
}
/// Switch on the right to shut down, which every user has but no program uses
/// unless it says so.
fn may_shut_down() -> io::Result<()> {
    let mut token = HANDLE::default();
    let mut wanted = TOKEN_PRIVILEGES {
        PrivilegeCount: 1,
        Privileges: [LUID_AND_ATTRIBUTES {
            Attributes: SE_PRIVILEGE_ENABLED,
            ..Default::default()
        }],
    };
    // SAFETY: the structures outlive the calls, the count is the number of rights
    // in the list, and the token is owned from the moment it is open.
    unsafe {
        OpenProcessToken(
            GetCurrentProcess(),
            TOKEN_ADJUST_PRIVILEGES | TOKEN_QUERY,
            &mut token,
        )?;
        let token = Owned(token);
        LookupPrivilegeValueW(
            PCWSTR::null(),
            SE_SHUTDOWN_NAME,
            &mut wanted.Privileges[0].Luid,
        )?;
        AdjustTokenPrivileges(
            token.0,
            false,
            Some(&wanted),
            size_of::<TOKEN_PRIVILEGES>() as u32,
            None,
            None,
        )?;
        // It counts as done even when the right is missing.
        if GetLastError() == ERROR_NOT_ALL_ASSIGNED {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_battery_is_understood() {
        let status = |line, flag, percent| {
            interpret(&SYSTEM_POWER_STATUS {
                ACLineStatus: line,
                BatteryFlag: flag,
                BatteryLifePercent: percent,
                ..Default::default()
            })
            .map(|b| (b.percent, b.charge))
        };
        assert_eq!(status(1, 128, 255), None);
        assert_eq!(status(1, 255, 255), None);
        assert_eq!(status(0, 1, 80), Some((Some(80), Charge::Falling)));
        assert_eq!(status(0, 255, 255), Some((None, Charge::Falling)));
        assert_eq!(status(1, 8, 40), Some((Some(40), Charge::Rising)));
        assert_eq!(status(1, 1, 100), Some((Some(100), Charge::Full)));
        assert_eq!(status(1, 1, 80), Some((Some(80), Charge::Resting)));
        println!("{:?}", battery());
    }

    /// Nothing else of `leave` can be tried without ending the test.
    #[test]
    fn this_user_may_shut_down() {
        may_shut_down().unwrap();
    }
}
