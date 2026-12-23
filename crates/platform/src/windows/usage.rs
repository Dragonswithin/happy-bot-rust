//! What a drive and the memory hold, and how large the folders in a folder are.
//!
//! On Linux the assistant asks `df` and `du`. Windows has neither, so this
//! module answers the same two questions. Folders are measured by the sizes
//! that a listing already carries, so no file is opened and nothing that only
//! exists in the cloud is downloaded. Everything here blocks.
use super::disk::{self, wide};
use std::{
    fs::Metadata,
    io,
    mem::size_of,
    path::{Path, PathBuf},
    time::Instant,
};
use windows::{
    Win32::{
        Storage::FileSystem::{GetVolumeInformationW, GetVolumePathNameW},
        System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX},
    },
    core::PCWSTR,
};

/// The memory of this computer in bytes, and what programs can still have of it.
#[derive(Clone, Copy, Debug)]
pub struct Memory {
    pub total: u64,
    pub free: u64,
}
pub fn memory() -> Option<Memory> {
    let mut status = MEMORYSTATUSEX {
        dwLength: size_of::<MEMORYSTATUSEX>() as u32,
        ..Default::default()
    };
    // SAFETY: the structure carries its size and is valid for writing.
    unsafe { GlobalMemoryStatusEx(&mut status) }.ok()?;
    Some(Memory {
        total: status.ullTotalPhys,
        free: status.ullAvailPhys,
    })
}

/// The drive that a path is on.
#[derive(Clone, Debug)]
pub struct Volume {
    /// Where its files begin, as in `C:\`.
    pub root: PathBuf,
    /// The name the user gave it. Empty for most.
    pub label: String,
    /// As in `NTFS`.
    pub format: String,
    /// Bytes this user can still write, and bytes in all.
    pub space: disk::Space,
}
pub fn volume(path: &Path) -> io::Result<Volume> {
    let text = |letters: &[u16]| {
        let end = letters.iter().position(|&c| c == 0);
        String::from_utf16_lossy(&letters[..end.unwrap_or(letters.len())])
    };
    let mut root = [0; 512];
    let (mut label, mut format) = ([0; 261], [0; 261]);
    let path = wide(path);
    // SAFETY: the path ends with a zero, and the buffers carry their lengths.
    unsafe {
        GetVolumePathNameW(PCWSTR(path.as_ptr()), &mut root)?;
        GetVolumeInformationW(
            PCWSTR(root.as_ptr()),
            Some(&mut label),
            None,
            None,
            None,
            Some(&mut format),
        )?;
    }
    let root = PathBuf::from(text(&root));
    Ok(Volume {
        space: disk::space(&root)?,
        root,
        label: text(&label),
        format: text(&format),
    })
}

/// Sizes in bytes of `folder` and of each folder directly in it, with all they
/// contain. Links are not followed. Whatever cannot be read counts as nothing,
/// and `until` ends the measuring with an error.
pub fn folders(folder: &Path, until: Instant) -> io::Result<Vec<(u64, PathBuf)>> {
    let mut sizes = Vec::new();
    let mut whole = 0;
    for entry in folder.read_dir()?.flatten() {
        let Ok(meta) = entry.metadata() else { continue };
        if !meta.is_dir() {
            whole += stored(&meta);
            continue;
        }
        let mut size = 0;
        let mut pending = vec![entry.path()];
        while let Some(dir) = pending.pop() {
            if Instant::now() >= until {
                return Err(io::Error::new(
                    io::ErrorKind::TimedOut,
                    "it holds too many files to measure in time. Choose a folder inside it",
                ));
            }
            for entry in dir.read_dir().into_iter().flatten().flatten() {
                match entry.metadata() {
                    Ok(meta) if meta.is_dir() => pending.push(entry.path()),
                    Ok(meta) => size += stored(&meta),
                    Err(_) => (),
                }
            }
        }
        whole += size;
        sizes.push((size, entry.path()));
    }
    sizes.push((whole, folder.to_owned()));
    Ok(sizes)
}
/// The size of a file that is on this computer, zero for one in the cloud.
fn stored(file: &Metadata) -> u64 {
    if disk::elsewhere(file) { 0 } else { file.len() }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{fs, time::Duration};

    #[test]
    fn the_memory_is_measured() {
        let memory = memory().unwrap();
        println!("{memory:?}");
        assert!(memory.total > 1 << 30 && memory.free > 0 && memory.free < memory.total);
    }

    #[test]
    fn a_drive_and_its_folders_are_measured() {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir_all(dir.path().join("big/deep")).unwrap();
        fs::create_dir(dir.path().join("small")).unwrap();
        fs::write(dir.path().join("big/deep/a.bin"), vec![0; 3000]).unwrap();
        fs::write(dir.path().join("small/b.bin"), vec![0; 20]).unwrap();
        fs::write(dir.path().join("c.bin"), vec![0; 100]).unwrap();
        let mut sizes = folders(dir.path(), Instant::now() + Duration::from_secs(20)).unwrap();
        sizes.sort();
        assert_eq!(
            sizes,
            [
                (20, dir.path().join("small")),
                (3000, dir.path().join("big")),
                (3120, dir.path().to_owned()),
            ]
        );
        assert!(folders(dir.path(), Instant::now()).is_err());
        let volume = volume(dir.path()).unwrap();
        assert!(disk::within(dir.path(), &volume.root), "{volume:?}");
        assert!(!volume.format.is_empty());
        assert!(volume.space.total >= volume.space.free);
    }
}
