//! The programs that run on this computer, and ending those of the user.
//!
//! `busiest` measures all of them the way Task Manager does, from one table of
//! Windows. Programs of Windows itself could not be opened to ask them. `find`
//! returns only programs of this user and keeps hold of them, so that a process
//! ID that Windows gives away again never ends another program. Everything here
//! blocks.
use super::{owner, process::Owned, user_sid};
use std::{
    collections::HashMap,
    io,
    mem::size_of,
    ptr, slice,
    thread::{available_parallelism, sleep},
    time::{Duration, Instant},
};
use windows::{
    Wdk::System::SystemInformation::{NtQuerySystemInformation, SYSTEM_INFORMATION_CLASS},
    Win32::{
        Foundation::{HWND, LPARAM, STATUS_INFO_LENGTH_MISMATCH, WAIT_OBJECT_0, WPARAM},
        System::{
            Threading::{
                OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE,
                PROCESS_TERMINATE, TerminateProcess, WaitForSingleObject,
            },
            WindowsProgramming::SYSTEM_PROCESS_INFORMATION,
        },
        UI::WindowsAndMessaging::{
            EnumWindows, GW_OWNER, GetWindow, GetWindowThreadProcessId, IsWindowVisible,
            PostMessageW, WM_CLOSE,
        },
    },
    core::BOOL,
};

const PROCESSES: SYSTEM_INFORMATION_CLASS = SYSTEM_INFORMATION_CLASS(5);
/// Where `Reserved1` holds the start and the time used so far. Windows keeps
/// this place, which its own Task Manager and other tools rely on.
const STARTED: usize = 24;
const IN_PROGRAM: usize = 32;
const IN_KERNEL: usize = 40;

/// A running program.
#[derive(Clone, Debug)]
pub struct Program {
    pub pid: u32,
    /// The name of its file, such as `notepad.exe`.
    pub name: String,
    /// The share of all processors it used while it was measured, in percent.
    pub processor: f64,
    /// The memory it occupies, in bytes. Programs count what they share.
    pub memory: u64,
}
struct State {
    name: String,
    started: i64,
    /// In units of 100 nanoseconds.
    used: i64,
    memory: u64,
}

/// Every program, measured for `time`.
pub fn busiest(time: Duration) -> io::Result<Vec<Program>> {
    let before = states()?;
    let start = Instant::now();
    sleep(time);
    let after = states()?;
    let processors = available_parallelism().map_or(1, usize::from) as f64;
    let whole = start.elapsed().as_nanos() as f64 / 100.0 * processors;
    Ok(after
        .into_iter()
        .map(|(pid, state)| {
            let used = before
                .get(&pid)
                .filter(|earlier| earlier.started == state.started)
                .map_or(state.used, |earlier| state.used - earlier.used);
            Program {
                pid,
                name: state.name,
                processor: (used as f64 / whole * 100.0).clamp(0.0, 100.0),
                memory: state.memory,
            }
        })
        .collect())
}
fn states() -> io::Result<HashMap<u32, State>> {
    let mut table: Vec<u64> = vec![0; 64 * 1024];
    let mut size = 0;
    loop {
        let room = (table.len() * size_of::<u64>()) as u32;
        // SAFETY: the buffer is as large as Windows is told.
        let status = unsafe {
            NtQuerySystemInformation(PROCESSES, table.as_mut_ptr().cast(), room, &mut size)
        };
        if status != STATUS_INFO_LENGTH_MISMATCH {
            status.ok()?;
            break;
        }
        // More programs may start before the next try.
        table = vec![0; (size.max(room) as usize + 64 * 1024) / size_of::<u64>()];
    }
    let end = size as usize;
    let mut found = HashMap::new();
    let mut at = 0;
    while at + size_of::<SYSTEM_PROCESS_INFORMATION>() <= end {
        // SAFETY: the entry lies inside the buffer, as checked. A name points
        // into the same buffer, which outlives this loop.
        let (entry, name) = unsafe {
            let entry = table.as_ptr().cast::<u8>().add(at);
            let entry = ptr::read_unaligned(entry.cast::<SYSTEM_PROCESS_INFORMATION>());
            let name = entry.ImageName;
            let name = if name.Buffer.is_null() {
                String::new()
            } else {
                String::from_utf16_lossy(slice::from_raw_parts(
                    name.Buffer.0,
                    usize::from(name.Length) / 2,
                ))
            };
            (entry, name)
        };
        let number = |from: usize| {
            let mut bytes = [0; 8];
            bytes.copy_from_slice(&entry.Reserved1[from..from + 8]);
            i64::from_le_bytes(bytes)
        };
        // The one without a name is the time in which nothing runs.
        if !name.is_empty() {
            found.insert(
                entry.UniqueProcessId.0 as usize as u32,
                State {
                    name,
                    started: number(STARTED),
                    used: number(IN_PROGRAM) + number(IN_KERNEL),
                    memory: entry.WorkingSetSize as u64,
                },
            );
        }
        if entry.NextEntryOffset == 0 {
            break;
        }
        at += entry.NextEntryOffset as usize;
    }
    Ok(found)
}

/// Whether the program with this process ID runs for this user and may be ended
/// by it. A program with the rights of an administrator may not.
pub fn is_mine(pid: u32) -> bool {
    Mine::open(pid, String::new()).is_some()
}
/// A program of this user.
#[derive(Debug)]
pub struct Mine {
    pub pid: u32,
    pub name: String,
    process: Owned,
}
impl Mine {
    fn open(pid: u32, name: String) -> Option<Self> {
        let rights = PROCESS_TERMINATE | PROCESS_SYNCHRONIZE | PROCESS_QUERY_LIMITED_INFORMATION;
        // SAFETY: a plain call. The handle is owned here.
        let process = Owned(unsafe { OpenProcess(rights, false, pid) }.ok()?);
        let user = owner(process.0).ok()?;
        (user_sid().ok()? == user).then_some(Self { pid, name, process })
    }
    /// The windows a person sees of it.
    fn windows(&self) -> Vec<HWND> {
        struct Search {
            pid: u32,
            found: Vec<HWND>,
        }
        unsafe extern "system" fn look(window: HWND, search: LPARAM) -> BOOL {
            // SAFETY: `search` is the structure below, which outlives the calls.
            // The window may be gone by now, and then the calls find nothing.
            unsafe {
                let search = &mut *(search.0 as *mut Search);
                let mut pid = 0;
                GetWindowThreadProcessId(window, Some(&mut pid));
                let on_its_own = GetWindow(window, GW_OWNER).is_err();
                if pid == search.pid && on_its_own && IsWindowVisible(window).as_bool() {
                    search.found.push(window);
                }
            }
            true.into()
        }
        let mut search = Search {
            pid: self.pid,
            found: Vec::new(),
        };
        // SAFETY: `look` is only called before this returns.
        let _ = unsafe { EnumWindows(Some(look), LPARAM(&raw mut search as isize)) };
        search.found
    }
    pub fn has_windows(&self) -> bool {
        !self.windows().is_empty()
    }
    /// Close its windows, so that it can still offer to save. A program without
    /// any ends at once.
    pub fn stop(&self) -> io::Result<()> {
        let windows = self.windows();
        // SAFETY: plain calls with a valid handle. A window that is gone is an
        // error, not a fault.
        unsafe {
            let mut asked = false;
            for window in windows {
                asked |= PostMessageW(Some(window), WM_CLOSE, WPARAM(0), LPARAM(0)).is_ok();
            }
            if !asked && !self.over(Duration::ZERO) {
                TerminateProcess(self.process.0, 1)?;
            }
        }
        Ok(())
    }
    /// Whether it has ended, after waiting for that at most this long.
    pub fn over(&self, wait: Duration) -> bool {
        let wait = u32::try_from(wait.as_millis()).unwrap_or(u32::MAX - 1);
        // SAFETY: the handle is open and may be waited for.
        unsafe { WaitForSingleObject(self.process.0, wait) == WAIT_OBJECT_0 }
    }
}
/// The programs of this user with this process ID, or with `wanted` in the name.
pub fn find(wanted: &str) -> io::Result<Vec<Mine>> {
    let number: Option<u32> = wanted.parse().ok();
    let wanted = wanted.to_lowercase();
    let mut found: Vec<_> = states()?
        .into_iter()
        .filter(|(pid, state)| match number {
            Some(number) => *pid == number,
            None => state.name.to_lowercase().contains(&wanted),
        })
        .filter_map(|(pid, state)| Mine::open(pid, state.name))
        .collect();
    found.sort_by_key(|program| program.pid);
    Ok(found)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        hint::black_box,
        process::{Command, Stdio, id},
        thread::spawn,
    };

    #[test]
    fn this_program_is_seen_at_work() {
        let until = Instant::now() + Duration::from_millis(900);
        let work = spawn(move || {
            while Instant::now() < until {
                black_box(0);
            }
        });
        let all = busiest(Duration::from_millis(500)).unwrap();
        work.join().unwrap();
        let me = all.iter().find(|p| p.pid == id()).unwrap();
        println!("{} programs, this one {me:?}", all.len());
        let one = 100.0 / available_parallelism().unwrap().get() as f64;
        assert!(me.processor > one / 4.0, "{me:?}");
        assert!(me.memory > 1024 * 1024 && me.memory < 1 << 32, "{me:?}");
        assert!(is_mine(id()));
        // The kernel, which belongs to nobody.
        assert!(all.iter().any(|p| p.pid == 4) && !is_mine(4));
    }

    #[test]
    fn only_the_wanted_program_ends() {
        let start = || {
            Command::new("ping.exe")
                .args(["-n", "60", "127.0.0.1"])
                .stdout(Stdio::null())
                .spawn()
                .unwrap()
        };
        let (mut one, mut other) = (start(), start());
        let named = find("PING").unwrap();
        for child in [&one, &other] {
            assert!(named.iter().any(|p| p.pid == child.id()), "{named:?}");
        }
        let found = find(&one.id().to_string()).unwrap();
        assert_eq!(found.len(), 1);
        assert!(!found[0].has_windows() && !found[0].over(Duration::ZERO));
        found[0].stop().unwrap();
        assert!(found[0].over(Duration::from_secs(5)));
        assert!(!one.wait().unwrap().success());
        assert!(other.try_wait().unwrap().is_none());
        other.kill().unwrap();
        other.wait().unwrap();
        // Ending what has ended is no failure.
        found[0].stop().unwrap();
    }
}
