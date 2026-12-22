//! Private files, link-safe opening and file identity on Windows.
//!
//! `linux/disk.rs` offers the same functions, so shared code asks these
//! questions instead of using access lists itself. "Private" means that only
//! this user, SYSTEM and the administrators have access. Such a folder carries
//! a protected access list that new entries inherit, so a file is private from
//! the moment it is created inside one, and nothing is taken over from the
//! folders above.
//!
//! All calls are short system calls on the caller's thread and keep no state.
use std::{
    ffi::c_void,
    fs::{File, OpenOptions},
    io,
    mem::size_of,
    os::windows::{
        ffi::OsStrExt,
        fs::{FileExt, OpenOptionsExt},
        io::AsRawHandle,
    },
    path::Path,
    ptr,
};
use windows::{
    Win32::{
        Foundation::{GENERIC_READ, HANDLE, HLOCAL, LocalFree},
        Security::{
            ACCESS_ALLOWED_ACE, ACE_HEADER, ACL, Authorization::*, DACL_SECURITY_INFORMATION,
            EqualSid, GetAce, IsWellKnownSid, OWNER_SECURITY_INFORMATION,
            PROTECTED_DACL_SECURITY_INFORMATION, PSECURITY_DESCRIPTOR, PSID, SECURITY_ATTRIBUTES,
            WinBuiltinAdministratorsSid, WinCreatorOwnerRightsSid, WinLocalSystemSid,
        },
        Storage::FileSystem::*,
    },
    core::{HSTRING, PCWSTR, PWSTR},
};

/// What a file or folder is, apart from its content.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Facts {
    /// The same volume and file number mean the same file, whatever its name.
    pub volume: u64,
    pub file: u128,
    /// More than one name means another path reaches the same content.
    pub links: u64,
    /// This user owns it, or the administrators do: Windows names their group
    /// as the owner of whatever a program with administrator rights creates.
    pub mine: bool,
    /// Nobody else can read or change it, apart from the administrators.
    pub private: bool,
    /// Nobody else can change it, apart from the administrators.
    pub guarded: bool,
}

fn wide(path: &Path) -> Vec<u16> {
    path.as_os_str().encode_wide().chain([0]).collect()
}
fn handle(file: &File) -> HANDLE {
    HANDLE(file.as_raw_handle())
}
fn information<T: Default>(file: &File, class: FILE_INFO_BY_HANDLE_CLASS) -> io::Result<T> {
    let mut info = T::default();
    // SAFETY: each caller pairs the class with the structure Windows fills.
    unsafe {
        GetFileInformationByHandleEx(
            handle(file),
            class,
            (&raw mut info).cast(),
            size_of::<T>() as u32,
        )?;
    }
    Ok(info)
}
/// Frees memory that a security function allocated.
struct Local(*mut c_void);
impl Drop for Local {
    fn drop(&mut self) {
        // SAFETY: the pointer came from LocalAlloc and is freed once.
        unsafe { LocalFree(Some(HLOCAL(self.0))) };
    }
}

pub fn facts(file: &File) -> io::Result<Facts> {
    let id: FILE_ID_INFO = information(file, FileIdInfo)?;
    let standard: FILE_STANDARD_INFO = information(file, FileStandardInfo)?;
    let user = super::user_sid()?;
    let me = PSID(user.as_ptr().cast_mut().cast());
    let (mut owner, mut list) = (PSID::default(), ptr::null_mut::<ACL>());
    let mut descriptor = PSECURITY_DESCRIPTOR::default();
    // SAFETY: the outputs point into `descriptor`, which `_free` keeps until the
    // end. An access list is a header followed by AceCount entries, and every
    // allow entry of this type starts like ACCESS_ALLOWED_ACE.
    unsafe {
        GetSecurityInfo(
            handle(file),
            SE_FILE_OBJECT,
            OWNER_SECURITY_INFORMATION | DACL_SECURITY_INFORMATION,
            Some(&mut owner),
            None,
            Some(&mut list),
            None,
            Some(&mut descriptor),
        )
        .ok()?;
        let _free = Local(descriptor.0);
        // Without a list everyone has full access.
        let (mut private, mut guarded) = (!list.is_null(), !list.is_null());
        for index in 0..list.as_ref().map_or(0, |l| u32::from(l.AceCount)) {
            let mut entry = ptr::null_mut();
            GetAce(list, index, &mut entry)?;
            match (*entry.cast::<ACE_HEADER>()).AceType {
                0 => {
                    let allow = &*entry.cast::<ACCESS_ALLOWED_ACE>();
                    let who = PSID((&raw const allow.SidStart).cast_mut().cast());
                    let trusted = EqualSid(who, me).is_ok()
                        || [
                            WinLocalSystemSid,
                            WinBuiltinAdministratorsSid,
                            WinCreatorOwnerRightsSid,
                        ]
                        .iter()
                        .any(|kind| IsWellKnownSid(who, *kind).as_bool());
                    if !trusted && allow.Mask != 0 {
                        private = false;
                        guarded &= allow.Mask & CHANGES == 0;
                    }
                }
                // A deny entry only takes access away.
                1 => {}
                _ => (private, guarded) = (false, false),
            }
        }
        Ok(Facts {
            volume: id.VolumeSerialNumber,
            file: u128::from_le_bytes(id.FileId.Identifier),
            links: standard.NumberOfLinks.into(),
            mine: EqualSid(owner, me).is_ok()
                || IsWellKnownSid(owner, WinBuiltinAdministratorsSid).as_bool(),
            private,
            guarded,
        })
    }
}
/// Rights that change a file, a folder or who may use it.
const CHANGES: u32 = FILE_WRITE_DATA.0
    | FILE_APPEND_DATA.0
    | FILE_WRITE_EA.0
    | FILE_WRITE_ATTRIBUTES.0
    | FILE_DELETE_CHILD.0
    | DELETE.0
    | WRITE_DAC.0
    | WRITE_OWNER.0
    | 0x5000_0000; // GENERIC_WRITE and GENERIC_ALL

/// The facts of `path` itself, also when it is a link.
pub fn facts_at(path: &Path) -> io::Result<Facts> {
    facts(&look(path)?)
}
/// A handle to the entry itself, for its facts only. Works for folders too.
fn look(path: &Path) -> io::Result<File> {
    OpenOptions::new()
        .access_mode((READ_CONTROL | FILE_READ_ATTRIBUTES).0)
        .custom_flags((FILE_FLAG_OPEN_REPARSE_POINT | FILE_FLAG_BACKUP_SEMANTICS).0)
        .open(path)
}

/// Run `f` with the access list of a private entry.
fn owner_only<T>(f: impl FnOnce(PSECURITY_DESCRIPTOR) -> io::Result<T>) -> io::Result<T> {
    let user = super::user_sid()?;
    // SAFETY: the SID is valid, and both results are freed after their use.
    unsafe {
        let mut name = PWSTR::null();
        ConvertSidToStringSidW(PSID(user.as_ptr().cast_mut().cast()), &mut name)?;
        let _name = Local(name.0.cast());
        let list = HSTRING::from(format!(
            "D:P(A;OICI;FA;;;SY)(A;OICI;FA;;;BA)(A;OICI;FA;;;{})",
            name.to_string().map_err(io::Error::other)?
        ));
        let mut descriptor = PSECURITY_DESCRIPTOR::default();
        ConvertStringSecurityDescriptorToSecurityDescriptorW(
            &list,
            SDDL_REVISION_1,
            &mut descriptor,
            None,
        )?;
        let _descriptor = Local(descriptor.0);
        f(descriptor)
    }
}
/// Create one private folder. An existing entry is an error.
pub fn private_dir(path: &Path) -> io::Result<()> {
    owner_only(|descriptor| {
        let security = SECURITY_ATTRIBUTES {
            nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: descriptor.0,
            bInheritHandle: false.into(),
        };
        let path = wide(path);
        // SAFETY: the path ends with a zero, and `security` outlives the call.
        unsafe { CreateDirectoryW(PCWSTR(path.as_ptr()), Some(&security))? };
        Ok(())
    })
}
/// Create the missing folders of `path` as private ones. Existing folders
/// keep their access.
pub fn private_dirs(path: &Path) -> io::Result<()> {
    if path.is_dir() {
        return Ok(());
    }
    if let Some(parent) = path.parent() {
        private_dirs(parent)?;
    }
    match private_dir(path) {
        // Another call created it in the meantime.
        Err(_) if path.is_dir() => Ok(()),
        result => result,
    }
}
/// Files these options create are private when their folder is; see the module.
pub fn private(options: &mut OpenOptions) -> &mut OpenOptions {
    options
}
/// Take everyone else's access to an existing file or folder away.
pub fn make_private(path: &Path) -> io::Result<()> {
    owner_only(|descriptor| {
        let path = wide(path);
        // SAFETY: the path ends with a zero, and the list lives in `descriptor`.
        unsafe {
            let (mut present, mut defaulted) = (false.into(), false.into());
            let mut list = ptr::null_mut();
            windows::Win32::Security::GetSecurityDescriptorDacl(
                descriptor,
                &mut present,
                &mut list,
                &mut defaulted,
            )?;
            SetNamedSecurityInfoW(
                PCWSTR(path.as_ptr()),
                SE_FILE_OBJECT,
                DACL_SECURITY_INFORMATION | PROTECTED_DACL_SECURITY_INFORMATION,
                None,
                None,
                Some(list),
                None,
            )
            .ok()?;
        }
        Ok(())
    })
}

/// Open an ordinary file. A link as the last part, a folder or a device is an
/// error. Replaces custom flags.
pub fn open_plain(options: &OpenOptions, path: &Path) -> io::Result<File> {
    let refused = || io::Error::other("not an ordinary file");
    let file = options
        .clone()
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT.0)
        .open(path)?;
    let tag: FILE_ATTRIBUTE_TAG_INFO = information(&file, FileAttributeTagInfo)?;
    if tag.FileAttributes & FILE_ATTRIBUTE_DIRECTORY.0 != 0 {
        return Err(refused());
    }
    if tag.FileAttributes & FILE_ATTRIBUTE_REPARSE_POINT.0 == 0 {
        // SAFETY: the handle is open.
        return match unsafe { GetFileType(handle(&file)) } {
            FILE_TYPE_DISK => Ok(file),
            _ => Err(refused()),
        };
    }
    // This bit marks links and mount points. Other reparse points are ordinary
    // files that a driver completes, such as OneDrive's files on demand.
    if tag.ReparseTag & 0x2000_0000 != 0 {
        return Err(refused());
    }
    let complete = options.clone().custom_flags(0).open(path)?;
    let (a, b) = (facts(&file)?, facts(&complete)?);
    if (a.volume, a.file) != (b.volume, b.file) {
        return Err(refused());
    }
    Ok(complete)
}

/// Rename within one volume. An existing target is an error, never replaced.
pub fn rename_new(from: &Path, to: &Path) -> io::Result<()> {
    let (from, to) = (wide(from), wide(to));
    // SAFETY: both paths end with a zero.
    unsafe {
        MoveFileExW(
            PCWSTR(from.as_ptr()),
            PCWSTR(to.as_ptr()),
            MOVEFILE_WRITE_THROUGH,
        )?;
    }
    Ok(())
}
/// Make a finished rename or creation in `dir` survive a power loss. NTFS
/// journals both, and a folder cannot be flushed without administrator rights.
pub fn sync_dir(_: &Path) -> io::Result<()> {
    Ok(())
}
/// Also moves the file's own position, unlike on Linux.
pub fn read_at(file: &File, buffer: &mut [u8], offset: u64) -> io::Result<usize> {
    file.seek_read(buffer, offset)
}

/// Bytes the user can still write to the volume of `path`, and its size.
#[derive(Clone, Copy, Debug)]
pub struct Space {
    pub free: u64,
    pub total: u64,
}
pub fn space(path: &Path) -> io::Result<Space> {
    // The call accepts folders only.
    let folder = match path.is_dir() {
        true => path,
        false => path.parent().unwrap_or(path),
    };
    let folder = wide(folder);
    let (mut free, mut total) = (0, 0);
    // SAFETY: the path ends with a zero, and both outputs are valid.
    unsafe {
        GetDiskFreeSpaceExW(
            PCWSTR(folder.as_ptr()),
            Some(&mut free),
            Some(&mut total),
            None,
        )?;
    }
    Ok(Space { free, total })
}

/// Hold a folder open so that nobody can rename, replace or delete it. A link
/// or a file is an error.
pub(super) fn pin(path: &Path) -> io::Result<File> {
    let folder = OpenOptions::new()
        .access_mode(GENERIC_READ.0)
        .share_mode((FILE_SHARE_READ | FILE_SHARE_WRITE).0)
        .custom_flags((FILE_FLAG_OPEN_REPARSE_POINT | FILE_FLAG_BACKUP_SEMANTICS).0)
        .open(path)?;
    let tag: FILE_ATTRIBUTE_TAG_INFO = information(&folder, FileAttributeTagInfo)?;
    if tag.FileAttributes & FILE_ATTRIBUTE_DIRECTORY.0 == 0
        || tag.FileAttributes & FILE_ATTRIBUTE_REPARSE_POINT.0 != 0
    {
        return Err(io::Error::other("not an ordinary folder"));
    }
    Ok(folder)
}
