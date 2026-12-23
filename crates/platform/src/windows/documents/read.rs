//! Read the text of PDF files, and the writing on their pages and on pictures.
//!
//! `text` asks the filter with which Windows Search reads PDF files. `page` draws
//! a page, and `writing` recognizes what is written on a picture.
use super::{LARGEST_PICTURE, document, stream};
use std::io;
use windows::{
    Data::Pdf::PdfPageRenderOptions,
    Graphics::Imaging::{
        BitmapAlphaMode, BitmapDecoder, BitmapPixelFormat, BitmapTransform, ColorManagementMode,
        ExifOrientationMode,
    },
    Media::Ocr::OcrEngine,
    Storage::Streams::{IRandomAccessStream, InMemoryRandomAccessStream},
    Win32::{
        Storage::IndexServer::{
            CHUNK_TEXT, FILTER_E_END_OF_CHUNKS, FILTER_E_NO_MORE_TEXT, FILTER_E_NO_TEXT,
            FILTER_S_LAST_TEXT, IFilter, STAT_CHUNK,
        },
        System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance, STGM_READ},
        UI::Shell::PropertiesSystem::IInitializeWithStream,
    },
    core::{GUID, HRESULT, Interface, PWSTR},
};

/// Windows' own PDF filter. Asking for the filter registered for PDF files could
/// load the one of another program.
const PDF_FILTER: GUID = GUID::from_u128(0x6c337b26_3e38_4f98_813b_fba18bab64f5);
/// Text beyond this is left out.
const LONGEST: usize = 32 * 1024 * 1024;

/// The text of each page, with a form feed after it. The filter puts a space where
/// a line ends, whatever it is asked for.
pub(super) fn text(file: &[u8]) -> io::Result<String> {
    let pieces = pieces(file)?;
    // The filter gives one piece for each page, also for an empty one. Should
    // that ever differ, the whole text counts as one page.
    let paged = document(file)
        .and_then(|d| Ok(d.PageCount()?))
        .is_ok_and(|pages| pages as usize == pieces.len());
    let mut whole = pieces.join(if paged { "\x0c" } else { "\n" });
    whole.push('\x0c');
    Ok(whole)
}
fn pieces(file: &[u8]) -> io::Result<Vec<String>> {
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
        let code = filter.Init(0, &[], &mut flags);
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

/// Draw page `number`, large enough to recognize ordinary print.
pub(super) fn page(file: &[u8], number: u32) -> io::Result<IRandomAccessStream> {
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
pub(super) fn writing(picture: &IRandomAccessStream) -> io::Result<String> {
    let decoder = BitmapDecoder::CreateAsync(picture)?.join()?;
    let (width, height) = (decoder.PixelWidth()?, decoder.PixelHeight()?);
    if u64::from(width) * u64::from(height) > LARGEST_PICTURE {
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
