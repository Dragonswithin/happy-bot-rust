//! Read and make documents, pictures, sound and video with the parts of Windows.
//!
//! Most of those parts are native code and the files come from anywhere, so the
//! daemon never calls them itself. It starts its own program for each file, and
//! `serve` is that program. It limits its memory first; the daemon limits its
//! time and ends it with its job (`process::Tree`). There are two kinds of work:
//!
//! - A `Part` is read (`read`). The file comes on the input, the text leaves on
//!   the output, and `arguments` say what is wanted.
//! - A `Job` makes a new file. It comes as JSON on the input after `MAKE`. The
//!   program reads the named files and writes the target, which must not exist.
//!   `pictures` converts and edits pictures, `media` sound and video, and `pages`
//!   joins PDF pages, which Windows itself cannot do.
//!
//! A failure is told in one line on the error output.
use serde::{Deserialize, Serialize};
use std::{
    fs,
    io::{self, Read, Write},
    mem::size_of,
    path::{Path, PathBuf},
};
use windows::{
    Data::Pdf::PdfDocument,
    Storage::Streams::{DataReader, IRandomAccessStream, InMemoryRandomAccessStream},
    Win32::{
        System::{
            Com::{CoIncrementMTAUsage, IStream},
            JobObjects::{
                AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_PROCESS_MEMORY,
                JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation,
                SetInformationJobObject,
            },
            Threading::GetCurrentProcess,
            WinRT::{BSOS_DEFAULT, CreateRandomAccessStreamOverStream},
        },
        UI::Shell::SHCreateMemStream,
    },
};

mod media;
mod pages;
mod pictures;
mod read;
pub use media::Sound;
pub use pages::Pages;
pub use pictures::{Edit, Format};

const READ: &str = "--read-document";
/// Starts the program that does a `Job`.
pub const MAKE: &str = "--make-document";
/// The exit code when Windows lacks an optional part: text recognition for the
/// user's languages, or its media features.
pub const MISSING: i32 = 3;
const GIGABYTE: usize = 1024 * 1024 * 1024;
/// The largest picture or PDF file that is taken into memory.
const LARGEST_FILE: u64 = GIGABYTE as u64;
/// Pixels of a picture, which take four bytes each.
const LARGEST_PICTURE: u64 = 120_000_000;

/// What to read from a file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    /// The text that a PDF file contains.
    Text,
    /// The writing that can be seen on this page of a PDF file, counted from 1.
    Page(u32),
    /// The writing that can be seen on a picture.
    Picture,
}
/// A file to make from others, which stay as they are.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Job {
    /// A picture, or a PDF file with a single page, in another format.
    Picture { source: PathBuf, to: Format },
    /// A changed copy of a picture in its own format.
    Edit { source: PathBuf, edit: Edit },
    /// Sound or video in another format.
    Media { source: PathBuf, to: Sound },
    /// One PDF file with pages of others, in this order.
    Pages(Vec<Pages>),
}

/// The arguments with which the daemon starts itself to read `part`.
pub fn arguments(part: Part) -> Vec<String> {
    let mut arguments = vec![READ.to_owned()];
    match part {
        Part::Text => arguments.push("text".into()),
        Part::Page(number) => arguments.extend(["page".into(), number.to_string()]),
        Part::Picture => arguments.push("picture".into()),
    }
    arguments
}
fn wanted(arguments: &[String]) -> Option<Part> {
    match arguments {
        [part] if part == "text" => Some(Part::Text),
        [part] if part == "picture" => Some(Part::Picture),
        [part, number] if part == "page" => number.parse().ok().map(Part::Page),
        _ => None,
    }
}
/// What the program that does `job` gets on its input.
pub fn order(job: &Job, target: &Path) -> io::Result<Vec<u8>> {
    Ok(serde_json::to_vec(&(job, target))?)
}

/// Do the work this process was started for, if it was. The value is its exit code.
pub fn serve() -> Option<i32> {
    let arguments: Vec<_> = std::env::args().skip(1).collect();
    let done = match arguments.split_first()? {
        (first, rest) if first == READ => serve_part(rest),
        (first, []) if first == MAKE => serve_job(),
        _ => return None,
    };
    Some(match done {
        Ok(()) => 0,
        Err(e) => {
            eprintln!("{e}");
            if e.kind() == io::ErrorKind::Unsupported {
                MISSING
            } else {
                1
            }
        }
    })
}
fn serve_part(arguments: &[String]) -> io::Result<()> {
    let part = wanted(arguments).ok_or_else(|| io::Error::other("unknown part of a document"))?;
    limit_memory(GIGABYTE)?;
    let mut file = Vec::new();
    io::stdin().read_to_end(&mut file)?;
    io::stdout().write_all(read_part(part, &file)?.as_bytes())
}
fn serve_job() -> io::Result<()> {
    limit_memory(4 * GIGABYTE)?;
    let (job, target): (Job, PathBuf) = serde_json::from_reader(io::stdin())?;
    make(&job, &target)
}
/// Far more than ordinary files need, and too little to stop the computer.
fn limit_memory(bytes: usize) -> io::Result<()> {
    let mut info = JOBOBJECT_EXTENDED_LIMIT_INFORMATION {
        ProcessMemoryLimit: bytes,
        ..Default::default()
    };
    info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_PROCESS_MEMORY;
    // SAFETY: `info` is the structure this information class expects. The handle
    // stays open until the process ends, and the job with it.
    unsafe {
        let job = CreateJobObjectW(None, None)?;
        SetInformationJobObject(
            job,
            JobObjectExtendedLimitInformation,
            (&raw const info).cast(),
            size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
        )?;
        AssignProcessToJobObject(job, GetCurrentProcess())?;
    }
    Ok(())
}

fn read_part(part: Part, file: &[u8]) -> io::Result<String> {
    prepare()?;
    match part {
        Part::Text => read::text(file),
        Part::Page(number) => read::writing(&read::page(file, number)?),
        Part::Picture => read::writing(&random_access(file)?),
    }
}
fn make(job: &Job, target: &Path) -> io::Result<()> {
    prepare()?;
    let made = match job {
        Job::Picture { source, to } => pictures::convert(&file(source)?, *to)?,
        Job::Edit { source, edit } => pictures::edit(&file(source)?, edit)?,
        Job::Pages(parts) => pages::join(parts)?,
        Job::Media { source, to } => return media::convert(source, *to, target),
    };
    let mut out = fs::File::create_new(target)?;
    out.write_all(&made)?;
    out.sync_all()
}
/// Let this process use the parts of Windows, whose own threads work with it.
fn prepare() -> io::Result<()> {
    // SAFETY: a plain call. The apartment stays for the rest of the process.
    unsafe { CoIncrementMTAUsage()? };
    Ok(())
}

fn file(path: &Path) -> io::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    fs::File::open(path)?
        .take(LARGEST_FILE + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() as u64 > LARGEST_FILE {
        return Err(io::Error::other("The file is too large."));
    }
    Ok(bytes)
}
fn stream(file: &[u8]) -> io::Result<IStream> {
    if u32::try_from(file.len()).is_err() {
        return Err(io::Error::other("The file is too large."));
    }
    // SAFETY: Windows copies the bytes before the call returns.
    unsafe { SHCreateMemStream(Some(file)) }.ok_or_else(|| io::Error::other("no memory"))
}
fn random_access(file: &[u8]) -> io::Result<IRandomAccessStream> {
    // SAFETY: the stream is valid and the interface is checked.
    Ok(unsafe { CreateRandomAccessStreamOverStream(&stream(file)?, BSOS_DEFAULT)? })
}
/// Everything that was written to `stream`.
fn written(stream: &InMemoryRandomAccessStream) -> io::Result<Vec<u8>> {
    let size = u32::try_from(stream.Size()?).map_err(io::Error::other)?;
    let reader = DataReader::CreateDataReader(&stream.GetInputStreamAt(0)?)?;
    let mut bytes = vec![0; reader.LoadAsync(size)?.join()? as usize];
    reader.ReadBytes(&mut bytes)?;
    Ok(bytes)
}
fn document(file: &[u8]) -> io::Result<PdfDocument> {
    Ok(PdfDocument::LoadFromStreamAsync(&random_access(file)?)?.join()?)
}

#[cfg(test)]
mod tests;
