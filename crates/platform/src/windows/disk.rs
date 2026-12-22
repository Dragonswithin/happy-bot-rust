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
    fmt,
    fs::{File, FileTimes, Metadata, OpenOptions},
    io,
    mem::size_of,
    os::windows::{
        ffi::OsStrExt,
        fs::{FileExt, MetadataExt, OpenOptionsExt, symlink_dir, symlink_file},
        io::AsRawHandle,
    },
    path::{Component, Path, PathBuf, Prefix},
    ptr,
};
use windows::{
    Win32::{
        Foundation::{ERROR_PRIVILEGE_NOT_HELD, GENERIC_READ, HANDLE, HLOCAL, LocalFree},
        Globalization::{CSTR_EQUAL, CompareStringOrdinal},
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

pub(super) fn wide(path: &Path) -> Vec<u16> {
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

/// Like `open_plain`, to change a file while no other program does. A program
/// that already writes to it is an error.
pub fn open_alone(options: &OpenOptions, path: &Path) -> io::Result<File> {
    open_plain(options.clone().share_mode(FILE_SHARE_READ.0), path)
}

/// The path without links, in the case and long form the disk has. Windows
/// answers in a form few programs accept, so an ordinary path loses its prefix.
pub fn canonicalize(path: &Path) -> io::Result<PathBuf> {
    let real = path.canonicalize()?;
    let plain = real
        .to_str()
        .and_then(|s| s.strip_prefix(r"\\?\"))
        .map(PathBuf::from)
        .filter(|p| happy_bot_core::paths::is_local(p));
    Ok(plain.unwrap_or(real))
}
/// Whether `path` is `root` or lies below it, by the names alone. As on the
/// disk, upper and lower case are the same.
pub fn within(path: &Path, root: &Path) -> bool {
    let same = |a: Component, b: Component| match (a, b) {
        (Component::Prefix(a), Component::Prefix(b)) => match (a.kind(), b.kind()) {
            (
                Prefix::Disk(a) | Prefix::VerbatimDisk(a),
                Prefix::Disk(b) | Prefix::VerbatimDisk(b),
            ) => a.eq_ignore_ascii_case(&b),
            (a, b) => a == b,
        },
        _ => {
            let text = |c: Component| c.as_os_str().encode_wide().collect::<Vec<_>>();
            // SAFETY: both strings carry their length and outlive the call.
            unsafe { CompareStringOrdinal(&text(a), &text(b), true) == CSTR_EQUAL }
        }
    };
    let mut parts = path.components();
    root.components()
        .all(|r| parts.next().is_some_and(|p| same(p, r)))
}
/// Whether two different paths name the same entry by the case of letters
/// alone, such as `Photo.JPG` and `photo.jpg`.
pub fn recased(a: &Path, b: &Path) -> bool {
    a != b && within(a, b) && within(b, a)
}
/// Make a link at `at`, a path that is still free. `target` may be relative.
pub fn link(target: &Path, at: &Path) -> io::Result<()> {
    let folder = at.parent().is_some_and(|dir| dir.join(target).is_dir());
    let made = if folder {
        symlink_dir(target, at)
    } else {
        symlink_file(target, at)
    };
    made.map_err(|e| {
        if e.raw_os_error() == Some(ERROR_PRIVILEGE_NOT_HELD.0 as i32) {
            io::Error::other("it holds a link, and Windows lets only administrators create links")
        } else {
            e
        }
    })
}
/// Give a copy, also of a link or a folder, the times of its source.
pub fn keep_times(source: &Metadata, copy: &Path) -> io::Result<()> {
    let times = FileTimes::new()
        .set_accessed(source.accessed()?)
        .set_modified(source.modified()?);
    OpenOptions::new()
        .access_mode(FILE_WRITE_ATTRIBUTES.0)
        .custom_flags((FILE_FLAG_OPEN_REPARSE_POINT | FILE_FLAG_BACKUP_SEMANTICS).0)
        .open(copy)?
        .set_times(times)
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
/// Give the finished file `new` the access that `old` has. Call `replace` next,
/// which does this on Windows.
pub fn keep_access(_: &Path, _: &File) -> io::Result<()> {
    Ok(())
}
/// Put the closed file `new` in the place of `old`, on the same volume. The
/// access list, the creation time and the mark of a downloaded file stay.
pub fn replace(new: &Path, old: &Path) -> io::Result<()> {
    let (new, old) = (wide(new), wide(old));
    // SAFETY: both paths end with a zero.
    unsafe {
        // Temporary files carry an attribute that keeps them out of backups.
        SetFileAttributesW(PCWSTR(new.as_ptr()), FILE_ATTRIBUTE_NORMAL)?;
        ReplaceFileW(
            PCWSTR(old.as_ptr()),
            PCWSTR(new.as_ptr()),
            None,
            REPLACE_FILE_FLAGS(0),
            None,
            None,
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

/// Whether Windows hides an entry, apart from a name with a dot.
pub fn concealed(entry: &Metadata) -> bool {
    entry.file_attributes() & FILE_ATTRIBUTE_HIDDEN.0 != 0
}
/// Whether reading a file would first download it, as with OneDrive's files
/// that are only in the cloud.
pub fn elsewhere(file: &Metadata) -> bool {
    let away = FILE_ATTRIBUTE_OFFLINE | FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS;
    file.file_attributes() & away.0 != 0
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

/// What is at a path, without following a link: which entry, and unchanged.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Identity {
    volume: u64,
    file: u128,
    kind: u32,
    size: u64,
    modified: i128,
}
impl Identity {
    /// Neither a folder nor a link.
    pub fn is_file(&self) -> bool {
        self.kind & (FILE_ATTRIBUTE_DIRECTORY | FILE_ATTRIBUTE_REPARSE_POINT).0 == 0
    }
}
/// An identity and the last change of any kind, to notice every write.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Stamp(Identity, i128);
impl Stamp {
    pub fn is_file(&self) -> bool {
        self.0.is_file()
    }
}
/// The document index stores this text, so its form must not change.
impl fmt::Display for Stamp {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Self(i, changed) = self;
        let Identity {
            volume,
            file,
            size,
            modified,
            ..
        } = i;
        write!(f, "{volume}:{file}:{size}:{modified}:{changed}")
    }
}
pub fn stamp(path: &Path) -> Option<Stamp> {
    stamp_of(&look(path).ok()?)
}
/// The stamp of an open file, whatever its name means by now.
pub fn stamp_of(file: &File) -> Option<Stamp> {
    let id: FILE_ID_INFO = information(file, FileIdInfo).ok()?;
    let basic: FILE_BASIC_INFO = information(file, FileBasicInfo).ok()?;
    let standard: FILE_STANDARD_INFO = information(file, FileStandardInfo).ok()?;
    let identity = Identity {
        volume: id.VolumeSerialNumber,
        file: u128::from_le_bytes(id.FileId.Identifier),
        kind: basic.FileAttributes,
        size: standard.EndOfFile as u64,
        modified: basic.LastWriteTime.into(),
    };
    Some(Stamp(identity, basic.ChangeTime.into()))
}
pub fn identity(path: &Path) -> Option<Identity> {
    stamp(path).map(|s| s.0)
}
