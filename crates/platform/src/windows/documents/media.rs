//! Convert sound and video with Windows' media features.
//!
//! Windows reads the usual kinds itself and more with codecs from its store. It
//! writes the ones in `Sound`. Some editions come without the media features.
//! The tags of a song are not taken along.
use serde::{Deserialize, Serialize};
use std::{fs, io, path::Path};
use windows::{
    Media::{
        MediaProperties::{AudioEncodingQuality, MediaEncodingProfile, VideoEncodingQuality},
        Transcoding::{MediaTranscoder, TranscodeFailureReason},
    },
    Storage::StorageFile,
    Win32::Foundation::{CLASS_E_CLASSNOTAVAILABLE, ERROR_MOD_NOT_FOUND, REGDB_E_CLASSNOTREG},
    core::{Error, HSTRING},
};

/// The formats Windows can write.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Sound {
    Mp3,
    M4a,
    Wav,
    Flac,
    /// Video, with its sound.
    Mp4,
}
impl Sound {
    /// The format with this file extension.
    pub fn named(extension: &str) -> Option<Self> {
        Some(match extension {
            "mp3" => Self::Mp3,
            "m4a" => Self::M4a,
            "wav" => Self::Wav,
            "flac" => Self::Flac,
            "mp4" => Self::Mp4,
            _ => return None,
        })
    }
}

fn told(e: Error) -> io::Error {
    let absent = [
        REGDB_E_CLASSNOTREG,
        CLASS_E_CLASSNOTAVAILABLE,
        ERROR_MOD_NOT_FOUND.to_hresult(),
    ];
    if absent.contains(&e.code()) {
        io::Error::new(
            io::ErrorKind::Unsupported,
            "This Windows has no media features.",
        )
    } else {
        io::Error::other(format!(
            "Windows could not convert this file ({}).",
            e.message().trim_end_matches(['.', ' '])
        ))
    }
}
/// The file at `path`, for the parts of Windows that do not take a path.
fn stored(path: &Path) -> windows::core::Result<StorageFile> {
    let path = path.to_string_lossy();
    // They do not know this spelling of a path.
    let path = path.strip_prefix(r"\\?\").unwrap_or(&path);
    StorageFile::GetFileFromPathAsync(&HSTRING::from(path))?.join()
}
pub(super) fn convert(source: &Path, to: Sound, target: &Path) -> io::Result<()> {
    fs::File::create_new(target)?;
    let (source, target) = (stored(source).map_err(told)?, stored(target).map_err(told)?);
    let profile = profile(&source, to)?;
    let transcoder = MediaTranscoder::new().map_err(told)?;
    // Some graphics drivers fail where Windows' own encoder works.
    transcoder.SetHardwareAccelerationEnabled(false)?;
    let ready = transcoder
        .PrepareFileTranscodeAsync(&source, &target, &profile)
        .and_then(|ready| ready.join())
        .map_err(told)?;
    if !ready.CanTranscode()? {
        return Err(io::Error::other(match ready.FailureReason()? {
            TranscodeFailureReason::CodecNotFound => {
                "Windows has no codec for this file. Its store offers some."
            }
            _ => "Windows cannot convert this file to that format.",
        }));
    }
    ready
        .TranscodeAsync()
        .and_then(|done| done.join())
        .map_err(told)
}
fn profile(source: &StorageFile, to: Sound) -> io::Result<MediaEncodingProfile> {
    let best = AudioEncodingQuality::High;
    let made = match to {
        Sound::Mp3 => MediaEncodingProfile::CreateMp3(best),
        Sound::M4a => MediaEncodingProfile::CreateM4a(best),
        Sound::Wav => MediaEncodingProfile::CreateWav(best),
        Sound::Flac => MediaEncodingProfile::CreateFlac(best),
        Sound::Mp4 => MediaEncodingProfile::CreateMp4(VideoEncodingQuality::HD1080p),
    }
    .map_err(told)?;
    if to != Sound::Mp4 {
        return Ok(made);
    }
    let given = MediaEncodingProfile::CreateFromFileAsync(source)
        .and_then(|given| given.join())
        .map_err(told)?;
    let shown = given
        .Video()
        .ok()
        .filter(|video| video.Width().is_ok_and(|width| width > 0))
        .ok_or_else(|| io::Error::other("This file has no moving picture."))?;
    // The size and the speed stay. The encoder needs even sides.
    let video = made.Video()?;
    let (width, height) = (shown.Width()? & !1, shown.Height()? & !1);
    video.SetWidth(width.max(2))?;
    video.SetHeight(height.max(2))?;
    let (rate, wanted) = (shown.FrameRate()?, video.FrameRate()?);
    let mut pictures = 30.0;
    if rate.Numerator()? > 0 && rate.Denominator()? > 0 {
        wanted.SetNumerator(rate.Numerator()?)?;
        wanted.SetDenominator(rate.Denominator()?)?;
        pictures = f64::from(rate.Numerator()?) / f64::from(rate.Denominator()?);
    }
    video.SetBitrate(bits(width, height, pictures))?;
    if given.Audio().is_err() {
        made.SetAudio(None)?;
    }
    Ok(made)
}
/// Bits for each second of video that looks like the original to most people.
fn bits(width: u32, height: u32, pictures: f64) -> u32 {
    let each = 0.12 * f64::from(width) * f64::from(height);
    (each * pictures.clamp(1.0, 120.0)).clamp(300_000.0, 50_000_000.0) as u32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn larger_videos_get_more_bits_within_limits() {
        assert_eq!(bits(160, 120, 10.0), 300_000);
        assert!((7_000_000..8_000_000).contains(&bits(1920, 1080, 30.0)));
        assert_eq!(bits(7680, 4320, 60.0), 50_000_000);
    }

    /// Two seconds of a tone.
    fn tone() -> Vec<u8> {
        let samples: Vec<u8> = (0..88_200)
            .flat_map(|i| {
                let value = (f64::from(i) * 440.0 * std::f64::consts::TAU / 44_100.0).sin();
                ((value * 12_000.0) as i16).to_le_bytes()
            })
            .collect();
        let size = samples.len() as u32;
        let mut file = b"RIFF".to_vec();
        file.extend((36 + size).to_le_bytes());
        file.extend(b"WAVEfmt \x10\0\0\0\x01\0\x01\0");
        file.extend(44_100u32.to_le_bytes());
        file.extend(88_200u32.to_le_bytes());
        file.extend(b"\x02\0\x10\0data");
        file.extend(size.to_le_bytes());
        file.extend(samples);
        file
    }
    fn facts(path: &Path) -> MediaEncodingProfile {
        MediaEncodingProfile::CreateFromFileAsync(&stored(path).unwrap())
            .unwrap()
            .join()
            .unwrap()
    }

    #[test]
    fn sound_and_video_change_their_format() {
        super::super::prepare().unwrap();
        let folder = tempfile::tempdir().unwrap();
        let place = |name: &str| folder.path().join(name);
        fs::write(place("tone.wav"), tone()).unwrap();
        let clip = include_bytes!("../../../tests/fixtures/clip.mkv");
        fs::write(place("clip.mkv"), clip).unwrap();
        for (from, to, kind) in [
            ("tone.wav", "tone.mp3", "MP3"),
            ("tone.wav", "tone.m4a", "AAC"),
            ("tone.wav", "tone.flac", "FLAC"),
            ("tone.mp3", "again.wav", "PCM"),
            ("clip.mkv", "clip.mp3", "MP3"),
            ("clip.mkv", "clip.mp4", "AAC"),
        ] {
            let sound = Sound::named(to.rsplit_once('.').unwrap().1).unwrap();
            let done = convert(&place(from), sound, &place(to));
            println!("{from} to {to}: {done:?}");
            if let Err(e) = &done
                && e.kind() == io::ErrorKind::Unsupported
                && std::env::var_os("HAPPY_BOT_MEDIA_REQUIRED").is_none()
            {
                println!("NOT CHECKED: this Windows has no media features");
                return;
            }
            done.unwrap();
            let facts = facts(&place(to));
            let audio = facts.Audio().unwrap();
            assert_eq!(audio.Subtype().unwrap().to_string_lossy(), kind, "{to}");
            let size = fs::metadata(place(to)).unwrap().len();
            println!("  {size} bytes, {} Hz", audio.SampleRate().unwrap());
            if sound == Sound::Mp4 {
                let video = facts.Video().unwrap();
                let shown = (video.Width().unwrap(), video.Height().unwrap());
                assert_eq!(shown, (160, 120));
            }
        }
        let none = convert(&place("tone.wav"), Sound::Mp4, &place("tone.mp4"));
        assert!(none.unwrap_err().to_string().contains("no moving picture"));
        fs::write(place("words.mp3"), "words").unwrap();
        assert!(convert(&place("words.mp3"), Sound::Wav, &place("x.wav")).is_err());
    }
}
