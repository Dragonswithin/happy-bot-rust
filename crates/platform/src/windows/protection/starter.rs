//! The two steps between Happy Bot and an isolated program.
//!
//! The first step makes a desktop of the program's own and starts the second
//! step there, because a program inherits the desktop of whoever starts it. That
//! keeps its windows off the user's screen. It is no barrier: Windows lets an
//! isolated program move to the user's desktop, where the rules still keep it
//! from other windows. The second step hands the rules to Windows, starts the
//! program and waits for it.
//!
//! Both read the order from the variable `ORDER`, which the isolated program
//! does not get. The second step keeps the hidden folders open while the program
//! runs: Windows denies them by path, and a folder with something open inside
//! cannot be renamed. When either step ends, Windows ends the program with it.
use super::{Errors, Order, REFUSED, Rules, environment};
use crate::windows::process::Owned;
use mxc_sdk::v1::{
    self, ContainerRequest, FilesystemPolicy, NetworkAction, NetworkEgressPolicy,
    NetworkIngressPolicy, NetworkPolicy, SpawnExtendedOptions, SpawnStdio, UiPolicy, WaitResult,
};
use std::{
    env,
    fs::{File, OpenOptions},
    hash::{BuildHasher, RandomState},
    io::{self, Write},
    mem::size_of,
    os::windows::fs::OpenOptionsExt,
    path::Path,
};
use windows::{
    Win32::{
        Foundation::{DUPLICATE_SAME_ACCESS, DuplicateHandle, HANDLE, HLOCAL, LocalFree},
        Security::{
            Authorization::{
                ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1,
            },
            PSECURITY_DESCRIPTOR, SECURITY_ATTRIBUTES,
        },
        Storage::FileSystem::{
            FILE_FLAG_BACKUP_SEMANTICS, FILE_SHARE_READ, FILE_SHARE_WRITE, GetDriveTypeW,
            GetLogicalDrives,
        },
        System::{
            Console::{GetStdHandle, STD_ERROR_HANDLE, STD_INPUT_HANDLE, STD_OUTPUT_HANDLE},
            StationsAndDesktops::{CloseDesktop, CreateDesktopW, DESKTOP_CONTROL_FLAGS, HDESK},
            Threading::{
                CREATE_NO_WINDOW, CreateProcessW, GetCurrentProcess, GetExitCodeProcess, INFINITE,
                PROCESS_INFORMATION, STARTF_USESTDHANDLES, STARTUPINFOW, WaitForSingleObject,
            },
        },
    },
    core::{HSTRING, PWSTR, w},
};

pub(super) const ORDER: &str = "HAPPY_BOT_PROTECTED";
pub(super) const OUTER: &str = "--protected";
const INNER: &str = "--protected-inside";

pub(super) fn serve() -> Option<i32> {
    let role = env::args_os().nth(1)?;
    let done = if role == OUTER {
        order().and_then(|order| beside(order.errors))
    } else if role == INNER {
        order().and_then(|order| inside(&order))
    } else {
        return None;
    };
    Some(done.unwrap_or_else(|why| {
        // Who reads only one of the two still learns the reason.
        let _ = writeln!(io::stderr(), "{why}");
        if role == OUTER {
            let _ = writeln!(io::stdout(), "{why}");
        }
        REFUSED
    }))
}
fn order() -> io::Result<Order> {
    let order = env::var(ORDER).map_err(|_| io::Error::other("Happy Bot gave no order."))?;
    Ok(serde_json::from_str(&order)?)
}

/// A desktop that isolated programs may use. It is gone when it is closed and
/// the last program on it has ended.
struct Desktop {
    handle: HDESK,
    name: Vec<u16>,
}
impl Desktop {
    fn new() -> io::Result<Self> {
        let unique = RandomState::new().hash_one(std::process::id());
        let name = HSTRING::from(format!("HappyBot{unique:016x}"));
        // SAFETY: every pointer outlives its call, and the access list that
        // Windows allocated is freed once.
        unsafe {
            // Its owner, SYSTEM and isolated programs (AC) may use it, the last
            // from their low integrity level (LW).
            let mut rules = PSECURITY_DESCRIPTOR::default();
            ConvertStringSecurityDescriptorToSecurityDescriptorW(
                w!("D:P(A;;GA;;;SY)(A;;GA;;;OW)(A;;GA;;;AC)S:(ML;;NW;;;LW)"),
                SDDL_REVISION_1,
                &mut rules,
                None,
            )?;
            let access = SECURITY_ATTRIBUTES {
                nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
                lpSecurityDescriptor: rules.0,
                bInheritHandle: false.into(),
            };
            const GENERIC_ALL: u32 = 0x1000_0000;
            let made = CreateDesktopW(
                &name,
                None,
                None,
                DESKTOP_CONTROL_FLAGS(0),
                GENERIC_ALL,
                Some(&access),
            );
            LocalFree(Some(HLOCAL(rules.0)));
            Ok(Self {
                handle: made?,
                name: name.iter().copied().chain([0]).collect(),
            })
        }
    }
}
impl Drop for Desktop {
    fn drop(&mut self) {
        // SAFETY: this value owns the open handle and closes it once.
        let _ = unsafe { CloseDesktop(self.handle) };
    }
}

/// The first step: run the second one on a desktop of its own.
fn beside(errors: Errors) -> io::Result<i32> {
    let mut desktop = Desktop::new()?;
    let own = env::current_exe()?;
    let mut line: Vec<u16> = format!("\"{}\" {INNER}", text(&own)?)
        .encode_utf16()
        .chain([0])
        .collect();
    // SAFETY: every pointer outlives its call, and the handles made here are
    // owned. The streams belong to this process and stay open.
    unsafe {
        let output = GetStdHandle(STD_OUTPUT_HANDLE)?;
        // The same pipe under a second handle, as Windows accepts none twice.
        let both = match errors {
            Errors::WithOutput => Some(twin(output)?),
            Errors::Apart => None,
        };
        let start = STARTUPINFOW {
            cb: size_of::<STARTUPINFOW>() as u32,
            lpDesktop: PWSTR(desktop.name.as_mut_ptr()),
            dwFlags: STARTF_USESTDHANDLES,
            hStdInput: GetStdHandle(STD_INPUT_HANDLE)?,
            hStdOutput: output,
            hStdError: match &both {
                Some(twin) => twin.0,
                None => GetStdHandle(STD_ERROR_HANDLE)?,
            },
            ..Default::default()
        };
        let mut process = PROCESS_INFORMATION::default();
        CreateProcessW(
            None,
            Some(PWSTR(line.as_mut_ptr())),
            None,
            None,
            true,
            CREATE_NO_WINDOW,
            None,
            None,
            &start,
            &mut process,
        )?;
        let (process, _thread) = (Owned(process.hProcess), Owned(process.hThread));
        WaitForSingleObject(process.0, INFINITE);
        let mut code = 0;
        GetExitCodeProcess(process.0, &mut code)?;
        Ok(code as i32)
    }
}
/// A second handle that a started program inherits.
fn twin(handle: HANDLE) -> io::Result<Owned> {
    let mut twin = HANDLE::default();
    // SAFETY: `handle` is open, and the new handle is owned by the caller.
    unsafe {
        let own = GetCurrentProcess();
        DuplicateHandle(own, handle, own, &mut twin, 0, true, DUPLICATE_SAME_ACCESS)?;
    }
    Ok(Owned(twin))
}

/// The second step: run the program under its rules.
fn inside(order: &Order) -> io::Result<i32> {
    let request = request(order.program.line()?, &order.rules)?;
    let _held = order
        .rules
        .hidden
        .iter()
        .map(|folder| hold(folder))
        .collect::<io::Result<Vec<_>>>()?;
    let mut options = SpawnExtendedOptions::default();
    options.stdio = SpawnStdio::Inherit;
    let mut process = v1::spawn_with_extended_options(request, options)
        .map_err(|e| io::Error::other(format!("Windows could not protect this command. {e}")))?;
    match process.wait() {
        Ok(WaitResult::Exited(code)) => Ok(code),
        // No time limit is set here, and the program may have run.
        Ok(WaitResult::TimedOut) => Ok(1),
        Err(e) => {
            eprintln!("Windows lost track of the command: {e}");
            Ok(1)
        }
    }
}
/// Keep a folder open without letting anyone rename or delete it.
fn hold(folder: &Path) -> io::Result<File> {
    OpenOptions::new()
        .read(true)
        .share_mode((FILE_SHARE_READ | FILE_SHARE_WRITE).0)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS.0)
        .open(folder)
        .map_err(|e| io::Error::other(format!("A private folder could not be protected. {e}")))
}

/// The rules in the words of the library.
pub(super) fn request(line: String, rules: &Rules) -> io::Result<ContainerRequest> {
    let paths = |all: &mut dyn Iterator<Item = &std::path::PathBuf>| {
        all.map(|path| text(path)).collect::<io::Result<Vec<_>>>()
    };
    let internet = match rules.internet {
        true => NetworkAction::Allow,
        false => NetworkAction::Deny,
    };
    Ok(ContainerRequest {
        filesystem: Some(FilesystemPolicy {
            readonly_paths: drives(),
            readwrite_paths: paths(&mut rules.writable.iter().chain([&rules.temporary]))?,
            denied_paths: paths(&mut rules.hidden.iter())?,
            ..Default::default()
        }),
        network: Some(NetworkPolicy {
            egress: Some(NetworkEgressPolicy {
                default: Some(internet),
                ..Default::default()
            }),
            ingress: Some(NetworkIngressPolicy {
                default: Some(NetworkAction::Deny),
                host_loopback: Some(NetworkAction::Deny),
            }),
            ..Default::default()
        }),
        // Without the window layer PowerShell, Git and Node never start. The
        // clipboard, simulated input, other programs' windows and system
        // settings stay blocked.
        ui: Some(UiPolicy {
            disable: false,
            ..Default::default()
        }),
        working_directory: Some(text(&rules.directory)?),
        environment: Some(environment::variables(rules)?),
        ..ContainerRequest::new(line)
    })
}
/// The drives of this computer, without those of other computers.
fn drives() -> Vec<String> {
    const REMOVABLE: u32 = 2;
    const FIXED: u32 = 3;
    // SAFETY: plain calls; each name outlives its call.
    let present = unsafe { GetLogicalDrives() };
    (0..26u8)
        .filter(|n| present & (1 << n) != 0)
        .map(|n| format!("{}:\\", char::from(b'A' + n)))
        .filter(|drive| {
            // SAFETY: see above.
            let kind = unsafe { GetDriveTypeW(&HSTRING::from(drive.as_str())) };
            // A card reader without a card is no place to read from.
            [REMOVABLE, FIXED].contains(&kind) && Path::new(drive).is_dir()
        })
        .collect()
}
/// The library takes paths as text only.
pub(super) fn text(path: &Path) -> io::Result<String> {
    path.to_str()
        .map(str::to_owned)
        .ok_or_else(|| io::Error::other("A folder has a name that Windows cannot write as text."))
}
