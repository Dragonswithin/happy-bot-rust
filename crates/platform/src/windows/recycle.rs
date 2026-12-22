//! The Recycle Bin: put something in, see what is in it, and take it back out.
//!
//! `put` asks the shell, as Explorer does, and refuses what the shell would
//! delete for good instead, such as a file on a server or one larger than the
//! bin. `list` and `restore` read the bin's own folders: each drive keeps one
//! per user, where an item is named `$R` and some characters, beside a small
//! `$I` record of the same characters with the original path and the time.
//! Restoring is a rename on the same drive, so it never replaces anything.
//!
//! No state is kept. Everything here blocks.
use super::{com, disk, user_sid};
use happy_bot_core::paths::is_local;
use std::{
    fs, io,
    path::{Path, PathBuf},
};
use windows::{
    Win32::{
        Foundation::{E_ABORT, HLOCAL, LocalFree},
        Security::{Authorization::ConvertSidToStringSidW, PSID},
        Storage::FileSystem::{GetDriveTypeW, GetLogicalDrives},
        System::{
            Com::{CLSCTX_INPROC_SERVER, CoCreateInstance},
            WindowsProgramming::DRIVE_FIXED,
        },
        UI::Shell::{
            FOF_NO_UI, FOFX_ADDUNDORECORD, FOFX_RECYCLEONDELETE, FileOperation, IFileOperation,
            IFileOperationProgressSink, IFileOperationProgressSink_Impl, IShellItem,
            SHCNE_UPDATEDIR, SHCNF_PATHW, SHChangeNotify, SHCreateItemFromParsingName,
            TSF_DELETE_RECYCLE_IF_POSSIBLE,
        },
    },
    core::{HRESULT, HSTRING, PCWSTR, PWSTR, Ref, Result},
};
use windows_core::implement;

/// Move one file or folder into the bin. An item the bin cannot take stays
/// where it is and is an error.
pub fn put(path: &Path) -> io::Result<()> {
    let _com = com::Apartment::enter();
    recycle(path).map_err(|e| {
        if e.code() == E_ABORT {
            io::Error::other(
                "the Recycle Bin cannot take it, so it would be deleted for good. Nothing was changed",
            )
        } else {
            e.into()
        }
    })?;
    if path.symlink_metadata().is_ok() {
        return Err(io::Error::other("Windows left it in place"));
    }
    Ok(())
}
fn recycle(path: &Path) -> Result<()> {
    // SAFETY: the interfaces are owned here and the path outlives the calls.
    unsafe {
        let operation: IFileOperation =
            CoCreateInstance(&FileOperation, None, CLSCTX_INPROC_SERVER)?;
        operation.SetOperationFlags(FOF_NO_UI | FOFX_ADDUNDORECORD | FOFX_RECYCLEONDELETE)?;
        let item: IShellItem = SHCreateItemFromParsingName(&HSTRING::from(path), None)?;
        let only: IFileOperationProgressSink = OnlyRecycle.into();
        operation.DeleteItem(&item, &only)?;
        operation.PerformOperations()?;
        if operation.GetAnyOperationsAborted()?.as_bool() {
            return Err(E_ABORT.into());
        }
    }
    Ok(())
}

/// Stops a deletion that would not go to the bin. The shell says so just before
/// it touches the item, and an error from here ends the operation.
#[implement(IFileOperationProgressSink)]
struct OnlyRecycle;
type Item<'a> = Ref<'a, IShellItem>;
impl IFileOperationProgressSink_Impl for OnlyRecycle_Impl {
    fn PreDeleteItem(&self, flags: u32, _: Item) -> Result<()> {
        if flags & TSF_DELETE_RECYCLE_IF_POSSIBLE.0 as u32 == 0 {
            return Err(E_ABORT.into());
        }
        Ok(())
    }
    fn StartOperations(&self) -> Result<()> {
        Ok(())
    }
    fn FinishOperations(&self, _: HRESULT) -> Result<()> {
        Ok(())
    }
    fn PreRenameItem(&self, _: u32, _: Item, _: &PCWSTR) -> Result<()> {
        Ok(())
    }
    fn PostRenameItem(&self, _: u32, _: Item, _: &PCWSTR, _: HRESULT, _: Item) -> Result<()> {
        Ok(())
    }
    fn PreMoveItem(&self, _: u32, _: Item, _: Item, _: &PCWSTR) -> Result<()> {
        Ok(())
    }
    fn PostMoveItem(
        &self,
        _: u32,
        _: Item,
        _: Item,
        _: &PCWSTR,
        _: HRESULT,
        _: Item,
    ) -> Result<()> {
        Ok(())
    }
    fn PreCopyItem(&self, _: u32, _: Item, _: Item, _: &PCWSTR) -> Result<()> {
        Ok(())
    }
    fn PostCopyItem(
        &self,
        _: u32,
        _: Item,
        _: Item,
        _: &PCWSTR,
        _: HRESULT,
        _: Item,
    ) -> Result<()> {
        Ok(())
    }
    fn PostDeleteItem(&self, _: u32, _: Item, _: HRESULT, _: Item) -> Result<()> {
        Ok(())
    }
    fn PreNewItem(&self, _: u32, _: Item, _: &PCWSTR) -> Result<()> {
        Ok(())
    }
    fn PostNewItem(
        &self,
        _: u32,
        _: Item,
        _: &PCWSTR,
        _: &PCWSTR,
        _: u32,
        _: HRESULT,
        _: Item,
    ) -> Result<()> {
        Ok(())
    }
    fn UpdateProgress(&self, _: u32, _: u32) -> Result<()> {
        Ok(())
    }
    fn ResetTimer(&self) -> Result<()> {
        Ok(())
    }
    fn PauseTimer(&self) -> Result<()> {
        Ok(())
    }
    fn ResumeTimer(&self) -> Result<()> {
        Ok(())
    }
}

/// Something in the bin.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Recycled {
    /// Where it was.
    pub original: PathBuf,
    /// When it was deleted, in the units of 100 ns that Windows counts in.
    pub deleted: u64,
    stored: PathBuf,
    record: PathBuf,
}

/// This user's folder in the bin of every drive built into this computer.
fn bins() -> Vec<PathBuf> {
    let Some(user) = sid() else {
        return Vec::new();
    };
    // SAFETY: plain calls, each with a zero-ended name of a drive.
    let drives = unsafe { GetLogicalDrives() };
    (0..26u8)
        .filter(|n| drives & 1 << n != 0)
        .map(|n| format!(r"{}:\", (b'A' + n) as char))
        .filter(|root| unsafe { GetDriveTypeW(&HSTRING::from(root.as_str())) } == DRIVE_FIXED)
        .map(|root| Path::new(&root).join("$Recycle.Bin").join(&user))
        .collect()
}
/// This user's identifier as text, such as `S-1-5-21-…-1001`.
fn sid() -> Option<String> {
    let sid = user_sid().ok()?;
    let mut text = PWSTR::null();
    // SAFETY: Windows allocates the string, which is copied and freed once.
    unsafe {
        ConvertSidToStringSidW(PSID(sid.as_ptr().cast_mut().cast()), &mut text).ok()?;
        let copy = text.to_string().ok();
        LocalFree(Some(HLOCAL(text.0.cast())));
        copy
    }
}

/// Everything in the bin that says where it came from, the latest last.
/// `drive` names the only drive to look at, as in `C:\`.
pub fn list(drive: Option<&Path>) -> Vec<Recycled> {
    let mut found: Vec<_> = bins()
        .iter()
        .filter(|bin| drive.is_none_or(|drive| disk::within(bin, drive)))
        .flat_map(|bin| recorded(bin))
        .collect();
    found.sort_by_key(|item| item.deleted);
    found
}
fn recorded(bin: &Path) -> Vec<Recycled> {
    let Ok(entries) = bin.read_dir() else {
        return Vec::new();
    };
    entries
        .flatten()
        .filter_map(|entry| {
            let name = entry.file_name().into_string().ok()?;
            let stored = bin.join(format!("$R{}", name.strip_prefix("$I")?));
            stored.symlink_metadata().ok()?;
            let record = entry.path();
            let (original, deleted) = parse(&happy_bot_core::read_regular(&record, 70_000).ok()?)?;
            Some(Recycled {
                original,
                deleted,
                stored,
                record,
            })
        })
        .collect()
}
/// The original path and the time in a record. Windows 10 and 11 write version
/// 2, with the length of the path; version 1 always has room for 260 letters.
fn parse(record: &[u8]) -> Option<(PathBuf, u64)> {
    let number = |at: usize| Some(u64::from_le_bytes(record.get(at..at + 8)?.try_into().ok()?));
    let text = match number(0)? {
        1 => record.get(24..)?,
        2 => {
            let letters = u32::from_le_bytes(record.get(24..28)?.try_into().ok()?);
            record
                .get(28..)?
                .get(..(letters as usize).checked_mul(2)?)?
        }
        _ => return None,
    };
    let letters: Vec<_> = text
        .as_chunks()
        .0
        .iter()
        .map(|&pair| u16::from_le_bytes(pair))
        .take_while(|&letter| letter != 0)
        .collect();
    let path = PathBuf::from(String::from_utf16(&letters).ok()?);
    is_local(&path).then_some((path, number(16)?))
}

/// Put the latest item that was at `original` back. `false` when none was. A
/// file that is there now is an error, and nothing is replaced.
pub fn restore(original: &Path) -> io::Result<bool> {
    let same = |item: &Recycled| {
        disk::within(&item.original, original) && disk::within(original, &item.original)
    };
    let Some(item) = list(None).into_iter().rfind(same) else {
        return Ok(false);
    };
    if let Some(parent) = original.parent() {
        fs::create_dir_all(parent)?;
    }
    disk::rename_new(&item.stored, &item.original)?;
    fs::remove_file(&item.record)?;
    // An open window of the bin and its picture on the desktop show the change.
    if let Some(bin) = item.record.parent().map(disk::wide) {
        // SAFETY: the flag says that the argument is a zero-ended path.
        unsafe {
            SHChangeNotify(
                SHCNE_UPDATEDIR,
                SHCNF_PATHW,
                Some(bin.as_ptr().cast()),
                None,
            )
        };
    }
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn record(version: u64, path: &str) -> Vec<u8> {
        let letters: Vec<_> = path.encode_utf16().chain([0]).collect();
        let mut out = Vec::new();
        for number in [version, 5, 133_000_000_000_000_000] {
            out.extend(number.to_le_bytes());
        }
        if version == 2 {
            out.extend((letters.len() as u32).to_le_bytes());
        }
        out.extend(letters.iter().flat_map(|letter| letter.to_le_bytes()));
        if version == 1 {
            out.resize(24 + 520, 0);
        }
        out
    }

    #[test]
    fn records_of_both_versions_are_read_and_bad_ones_are_not() {
        let path = r"C:\Users\demo\Café 🦀.txt";
        for version in [1, 2] {
            let (original, deleted) = parse(&record(version, path)).unwrap();
            assert_eq!(original, Path::new(path));
            assert_eq!(deleted, 133_000_000_000_000_000);
        }
        let whole = record(2, path);
        for end in [0, 7, 20, 26, 30, whole.len() - 1] {
            assert_eq!(parse(&whole[..end]), None, "{end}");
        }
        assert_eq!(parse(&record(3, path)), None);
        assert_eq!(parse(&record(2, r"\\server\share\file.txt")), None);
    }

    #[test]
    fn items_need_both_their_content_and_their_record() {
        let dir = tempfile::tempdir().unwrap();
        let bin = dir.path();
        fs::write(bin.join("$RABC123.txt"), "x").unwrap();
        fs::write(bin.join("$IABC123.txt"), record(2, r"C:\a b.txt")).unwrap();
        fs::write(bin.join("$RDEF456.txt"), "no record").unwrap();
        fs::write(bin.join("$IGHI789.txt"), record(2, r"C:\gone.txt")).unwrap();
        let found = recorded(bin);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].original, Path::new(r"C:\a b.txt"));
        assert_eq!(found[0].stored, bin.join("$RABC123.txt"));
    }
}
