//! Read PDF files and pictures with the parts that Windows brings along.
//!
//! `text` asks the filter with which Windows Search reads PDF files, `page` draws
//! one page and recognizes the writing on it, and `recognize` does that with a
//! picture. All of these are Microsoft's own native code and the files come from
//! anywhere, so the daemon never calls them itself. It starts its own program with
//! `arguments` for each file, writes the file to its input and reads the text from
//! its output. `serve` is that program. It limits its memory first, and the daemon
//! limits its time and ends it with its job (`process::Tree`).
use std::{
    io::{self, Read, Write},
    mem::size_of,
};
use windows::{
    Data::Pdf::{PdfDocument, PdfPageRenderOptions},
    Graphics::Imaging::{
        BitmapAlphaMode, BitmapDecoder, BitmapPixelFormat, BitmapTransform, ColorManagementMode,
        ExifOrientationMode,
    },
    Media::Ocr::OcrEngine,
    Storage::Streams::{IRandomAccessStream, InMemoryRandomAccessStream},
    Win32::{
        Storage::IndexServer::{
            CHUNK_TEXT, FILTER_E_END_OF_CHUNKS, FILTER_E_NO_MORE_TEXT, FILTER_E_NO_TEXT,
            FILTER_S_LAST_TEXT, IFILTER_INIT_CANON_PARAGRAPHS, IFILTER_INIT_CANON_SPACES,
            IFILTER_INIT_HARD_LINE_BREAKS, IFilter, STAT_CHUNK,
        },
        System::{
            Com::{
                CLSCTX_INPROC_SERVER, CoCreateInstance, CoIncrementMTAUsage, IStream, STGM_READ,
            },
            JobObjects::{
                AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_PROCESS_MEMORY,
                JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation,
                SetInformationJobObject,
            },
            Threading::GetCurrentProcess,
            WinRT::{BSOS_DEFAULT, CreateRandomAccessStreamOverStream},
        },
        UI::Shell::{PropertiesSystem::IInitializeWithStream, SHCreateMemStream},
    },
    core::{GUID, HRESULT, Interface, PWSTR},
};

const START: &str = "--read-document";
/// The exit code when Windows has no text recognition for the user's languages.
pub const NO_RECOGNITION: i32 = 3;
/// Windows' own PDF filter. Asking for the filter registered for PDF files could
/// load the one of another program.
const PDF_FILTER: GUID = GUID::from_u128(0x6c337b26_3e38_4f98_813b_fba18bab64f5);
const FORM: i32 =
    IFILTER_INIT_CANON_PARAGRAPHS.0 | IFILTER_INIT_HARD_LINE_BREAKS.0 | IFILTER_INIT_CANON_SPACES.0;
/// Far more than an ordinary document needs, and too little to stop the computer.
const MEMORY: usize = 1024 * 1024 * 1024;
/// Text beyond this is left out.
const LONGEST: usize = 32 * 1024 * 1024;
/// Pixels of a picture, which take four bytes each.
const LARGEST: u64 = 120_000_000;

/// What to read from the file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    /// The text that a PDF file contains.
    Text,
    /// The writing that can be seen on this page of a PDF file, counted from 1.
    Page(u32),
    /// The writing that can be seen on a picture.
    Picture,
}

/// The arguments with which the daemon starts itself to read `part`.
pub fn arguments(part: Part) -> Vec<String> {
    let mut arguments = vec![START.to_owned()];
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
/// Be the reader if this process was started as one. The value is its exit code.
pub fn serve() -> Option<i32> {
    let mut given = std::env::args().skip(1);
    if given.next().as_deref() != Some(START) {
        return None;
    }
    let part = wanted(&given.collect::<Vec<_>>());
    let done = part
        .ok_or_else(|| io::Error::other("unknown part of a document"))
        .and_then(|part| {
            limit_memory()?;
            let mut file = Vec::new();
            io::stdin().read_to_end(&mut file)?;
            io::stdout().write_all(read(part, &file)?.as_bytes())
        });
    Some(match done {
        Ok(()) => 0,
        Err(e) => {
            eprintln!("{e}");
            if e.kind() == io::ErrorKind::Unsupported {
                NO_RECOGNITION
            } else {
                1
            }
        }
    })
}
fn limit_memory() -> io::Result<()> {
    let mut info = JOBOBJECT_EXTENDED_LIMIT_INFORMATION {
        ProcessMemoryLimit: MEMORY,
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

fn read(part: Part, file: &[u8]) -> io::Result<String> {
    // SAFETY: a plain call. The apartment stays for the rest of the process,
    // because Windows' own threads work in it.
    unsafe { CoIncrementMTAUsage()? };
    Ok(match part {
        Part::Text => text(file)?,
        Part::Page(number) => writing(&page(file, number)?)?,
        Part::Picture => writing(&random_access(file)?)?,
    })
}
fn stream(file: &[u8]) -> io::Result<IStream> {
    if u32::try_from(file.len()).is_err() {
        return Err(io::Error::other("the file is too large"));
    }
    // SAFETY: Windows copies the bytes before the call returns.
    unsafe { SHCreateMemStream(Some(file)) }.ok_or_else(|| io::Error::other("no memory"))
}

/// The text of each page, with a form feed after it.
fn text(file: &[u8]) -> io::Result<String> {
    let pieces = pieces(file, FORM)?;
    // The filter gives one piece for each page, also for an empty one. Should
    // that ever differ, the whole text counts as one page.
    let paged = document(file)
        .and_then(|d| Ok(d.PageCount()?))
        .is_ok_and(|pages| pages as usize == pieces.len());
    let mut whole = pieces.join(if paged { "\x0c" } else { "\n" });
    whole.push('\x0c');
    Ok(whole)
}
fn pieces(file: &[u8], form: i32) -> io::Result<Vec<String>> {
    let failed = |code: i32| io::Error::from(windows::core::Error::from(HRESULT(code)));
    let mut found = Vec::new();
    let mut length = 0;
    // SAFETY: the interfaces are checked by the calls that return them. Every
    // pointer refers to a value here that outlives its call, and the filter gets
    // the true size of the buffer.
    unsafe {
        let filter: IFilter = CoCreateInstance(&PDF_FILTER, None, CLSCTX_INPROC_SERVER)?;
        filter
            .cast::<IInitializeWithStream>()?
            .Initialize(&stream(file)?, STGM_READ.0)?;
        let mut flags = 0;
        let code = filter.Init(form as u32, &[], &mut flags);
        if code < 0 {
            return Err(failed(code));
        }
        let mut buffer = vec![0u16; 16 * 1024];
        while length < LONGEST {
            let mut about = STAT_CHUNK::default();
            let code = filter.GetChunk(&mut about);
            if code == FILTER_E_END_OF_CHUNKS.0 {
                break;
            }
            if code < 0 {
                return Err(failed(code));
            }
            if about.flags != CHUNK_TEXT {
                continue;
            }
            let mut words = Vec::new();
            loop {
                let mut count = buffer.len() as u32;
                let code = filter.GetText(&mut count, PWSTR(buffer.as_mut_ptr()));
                if code == FILTER_E_NO_MORE_TEXT.0 || code == FILTER_E_NO_TEXT.0 {
                    break;
                }
                if code < 0 {
                    return Err(failed(code));
                }
                words.extend_from_slice(&buffer[..buffer.len().min(count as usize)]);
                length += count as usize;
                if code == FILTER_S_LAST_TEXT.0 || length >= LONGEST {
                    break;
                }
            }
            found.push(String::from_utf16_lossy(&words).replace('\0', ""));
        }
    }
    Ok(found)
}

fn random_access(file: &[u8]) -> io::Result<IRandomAccessStream> {
    // SAFETY: the stream is valid and the interface is checked.
    Ok(unsafe { CreateRandomAccessStreamOverStream(&stream(file)?, BSOS_DEFAULT)? })
}
fn document(file: &[u8]) -> io::Result<PdfDocument> {
    Ok(PdfDocument::LoadFromStreamAsync(&random_access(file)?)?.join()?)
}
/// Draw page `number`, large enough to recognize ordinary print.
fn page(file: &[u8], number: u32) -> io::Result<IRandomAccessStream> {
    const DOTS_PER_INCH: f32 = 200.0;
    const LONGEST_SIDE: f32 = 3200.0;
    let document = document(file)?;
    let number = number
        .checked_sub(1)
        .ok_or_else(|| io::Error::other("pages count from 1"))?;
    let page = document.GetPage(number)?;
    // Windows measures a page in 1/96 of an inch.
    let size = page.Size()?;
    let longest = size.Width.max(size.Height).max(1.0);
    let scale = (DOTS_PER_INCH / 96.0).min(LONGEST_SIDE / longest);
    let options = PdfPageRenderOptions::new()?;
    options.SetDestinationWidth((size.Width * scale).max(1.0) as u32)?;
    options.SetDestinationHeight((size.Height * scale).max(1.0) as u32)?;
    options.SetIsIgnoringHighContrast(true)?;
    let picture = InMemoryRandomAccessStream::new()?;
    page.RenderWithOptionsToStreamAsync(&picture, &options)?
        .join()?;
    picture.Seek(0)?;
    Ok(picture.cast()?)
}
/// The lines of writing on a picture, in the languages the user reads.
fn writing(picture: &IRandomAccessStream) -> io::Result<String> {
    let decoder = BitmapDecoder::CreateAsync(picture)?.join()?;
    let (width, height) = (decoder.PixelWidth()?, decoder.PixelHeight()?);
    if u64::from(width) * u64::from(height) > LARGEST {
        return Err(io::Error::other("the picture is too large"));
    }
    let transform = BitmapTransform::new()?;
    let (longest, allowed) = (width.max(height), OcrEngine::MaxImageDimension()?);
    if longest > allowed {
        let smaller =
            |side: u32| (u64::from(side) * u64::from(allowed) / u64::from(longest)).max(1) as u32;
        transform.SetScaledWidth(smaller(width))?;
        transform.SetScaledHeight(smaller(height))?;
    }
    let bitmap = decoder
        .GetSoftwareBitmapTransformedAsync(
            BitmapPixelFormat::Bgra8,
            BitmapAlphaMode::Premultiplied,
            &transform,
            ExifOrientationMode::RespectExifOrientation,
            ColorManagementMode::DoNotColorManage,
        )?
        .join()?;
    let engine = OcrEngine::TryCreateFromUserProfileLanguages()
        .map_err(|_| io::Error::new(io::ErrorKind::Unsupported, "no text recognition"))?;
    let mut text = String::new();
    for line in engine.RecognizeAsync(&bitmap)?.join()?.Lines()? {
        text.push_str(&line.Text()?.to_string_lossy());
        text.push('\n');
    }
    Ok(text)
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Storage::Streams::DataReader;

    /// A PDF file with these lines on its pages, in letters of this size.
    fn pdf(size: usize, pages: &[&[&str]]) -> Vec<u8> {
        let kids: Vec<_> = (0..pages.len())
            .map(|i| format!("{} 0 R", 4 + 2 * i))
            .collect();
        let mut objects =
            vec![
            b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
            format!("<< /Type /Pages /Kids [{}] /Count {} >>", kids.join(" "), pages.len()).into(),
            b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>"
                .to_vec(),
        ];
        for (i, lines) in pages.iter().enumerate() {
            objects.push(
                format!(
                    "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 595 842] /Contents {} 0 R \
                     /Resources << /Font << /F1 3 0 R >> >> >>",
                    5 + 2 * i
                )
                .into(),
            );
            let mut drawn =
                format!("BT /F1 {size} Tf 60 760 Td {} TL\n", size * 5 / 4).into_bytes();
            for line in *lines {
                drawn.push(b'(');
                // The characters used here have the same number in this encoding.
                drawn.extend(line.chars().map(|c| c as u8));
                drawn.extend(b") Tj T*\n");
            }
            drawn.extend(b"ET");
            let mut object = format!("<< /Length {} >>\nstream\n", drawn.len()).into_bytes();
            object.extend(drawn);
            object.extend(b"\nendstream");
            objects.push(object);
        }
        let mut file = b"%PDF-1.4\n".to_vec();
        let mut places = String::new();
        for (i, object) in objects.iter().enumerate() {
            places += &format!("{:010} 00000 n \n", file.len());
            file.extend(format!("{} 0 obj\n", i + 1).into_bytes());
            file.extend(object);
            file.extend(b"\nendobj\n");
        }
        let (count, end) = (objects.len() + 1, file.len());
        file.extend(
            format!(
                "xref\n0 {count}\n0000000000 65535 f \n{places}trailer\n<< /Size {count} /Root 1 0 R >>\nstartxref\n{end}\n%%EOF\n"
            )
            .into_bytes(),
        );
        file
    }

    /// The picture of a page as a file.
    fn picture(file: &[u8], number: u32) -> Vec<u8> {
        let drawn = page(file, number).unwrap();
        let size = drawn.Size().unwrap() as u32;
        let reader = DataReader::CreateDataReader(&drawn.GetInputStreamAt(0).unwrap()).unwrap();
        reader.LoadAsync(size).unwrap().join().unwrap();
        let mut bytes = vec![0; size as usize];
        reader.ReadBytes(&mut bytes).unwrap();
        bytes
    }

    #[test]
    fn the_text_and_the_writing_on_a_page_are_read() {
        let file = pdf(
            24,
            &[
                &["The invoice number is 48213.", "Grüße aus Köln"],
                &[],
                &["Second letter about the garden"],
            ],
        );
        let whole = read(Part::Text, &file).unwrap();
        let pages: Vec<_> = whole.split('\x0c').map(str::trim).collect();
        for form in [0, 1, 2, 4, 8, 16, 1024, 4096] {
            println!("form {form}: {:?}", pieces(&file, form));
        }
        assert_eq!(pages.len(), 4, "{whole:?}");
        assert!(
            pages[0].contains("invoice number is 48213") && pages[0].contains("Grüße aus Köln")
        );
        assert_eq!((pages[1], pages[3]), ("", ""));
        assert!(pages[2].contains("about the garden"));

        let seen = |number| read(Part::Page(number), &file);
        assert!(seen(1).unwrap().contains("48213"));
        assert_eq!(seen(2).unwrap().trim(), "");
        assert!(seen(3).unwrap().contains("garden"));
        assert!(seen(4).is_err() && seen(0).is_err());
        let picture = read(Part::Picture, &picture(&file, 1)).unwrap();
        println!("picture: {picture:?}");
        assert!(picture.contains("invoice number is 48213"));
    }

    #[test]
    fn a_long_page_is_read_to_its_end() {
        let lines: Vec<_> = (0..150)
            .map(|n| format!("Line {n} {}", "of a page with very small print ".repeat(5)))
            .collect();
        let lines: Vec<_> = lines.iter().map(String::as_str).collect();
        let whole = read(Part::Text, &pdf(4, &[&lines, &["The end"]])).unwrap();
        println!("{} characters", whole.len());
        assert_eq!(whole.matches("very small print").count(), 150 * 5);
        assert!(whole.contains("Line 149"));
        assert_eq!(whole.matches('\x0c').count(), 2);
    }

    #[test]
    fn a_damaged_file_is_an_error() {
        let file = pdf(24, &[&["Words"]]);
        for part in [Part::Text, Part::Page(1), Part::Picture] {
            for damaged in [&b"nothing"[..], &file[..40], b""] {
                let read = read(part, damaged);
                println!("{part:?} of {} bytes: {read:?}", damaged.len());
                assert!(read.is_err());
            }
        }
    }

    #[test]
    fn arguments_come_back_as_the_part() {
        for part in [Part::Text, Part::Page(12), Part::Picture] {
            assert_eq!(wanted(&arguments(part)[1..]), Some(part));
        }
        assert_eq!(wanted(&["page".into(), "-1".into()]), None);
    }
}
