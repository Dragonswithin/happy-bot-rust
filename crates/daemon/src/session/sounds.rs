//! Play only the installed cue named by the active mascot settings. A Happy Bot
//! without a desktop plays none (`always_on`).
//!
//! A suspended output (PipeWire sleeps idle sinks after a few seconds) drops
//! the start of the first stream while it wakes, which swallows a 0.25 s cue
//! on Bluetooth headsets, HDMI screens and power-saving codecs alike. When
//! `pactl` reports the default sink suspended, or cannot tell, the cue is
//! piped to the player with `LEAD_IN` of silence in front; an awake sink plays
//! the file as is. Windows tells nothing about its output, so a cue always has
//! the silence there, and the system plays it itself.
//!
//! `AUDIO` serializes cues and previews with voice recording: the listener
//! holds it while it records (`speech::listen`), so `/sound/play` stays quiet
//! and a preview reports busy meanwhile.
#[cfg(target_os = "linux")]
use super::process;
use super::{
    Session,
    api::{self, Fault, Input, Result},
    platform,
};
use happy_bot_core::schema::Ui;
use std::path::PathBuf;
use tokio::sync::Mutex;

pub(super) static AUDIO: Mutex<()> = Mutex::const_new(());
const THEMES: &[&str] = &[
    "dotty", "nixie", "orbit", "pip", "pixel", "rivet", "sonar", "sprig", "sprocket", "wand",
];
const EVENTS: &[&str] = &[
    "open",
    "error",
    "complete",
    "alarm",
    "reminder",
    "attention",
    "mic_ready",
    "mic_done",
    "background",
    "nudge",
];
fn asset(theme: &str, event: &str) -> Option<PathBuf> {
    if !THEMES.contains(&theme) || !EVENTS.contains(&event) {
        return None;
    }
    let dir = std::env::current_exe().ok()?.parent()?.to_owned();
    let mut roots = vec![
        dir.parent()?.join("share"),
        dir.join("desktop/share"),
        platform::data_root().parent()?.to_owned(),
    ];
    roots.extend(std::env::split_paths(
        &std::env::var_os("XDG_DATA_DIRS").unwrap_or_else(|| "/usr/local/share:/usr/share".into()),
    ));
    roots.iter().filter(|d|d.is_absolute()).map(|d|d.join(format!("plasma/plasmoids/io.github.dragonswithin.happybot.rust/contents/sounds/{theme}/{event}.wav"))).find(|p|p.is_file())
}
/// Silence put before a cue while the output wakes, in milliseconds.
const LEAD_IN: u32 = 500;
/// Whether the default output is asleep; unknown counts as asleep.
#[cfg(target_os = "linux")]
async fn asleep() -> bool {
    let (Ok(name), Ok(sinks)) = (
        process::text("pactl", &["get-default-sink"]).await,
        process::text("pactl", &["list", "short", "sinks"]).await,
    ) else {
        return true;
    };
    sinks
        .lines()
        .map(|line| line.split('\t').collect::<Vec<_>>())
        .find(|f| f.get(1) == Some(&name.trim()))
        .is_none_or(|f| f.last() == Some(&"SUSPENDED"))
}
/// `wav` with `ms` of silence before its samples, for a PCM file holding a
/// `fmt ` chunk then a `data` chunk, as every bundled cue does.
fn lead_in(wav: &[u8], ms: u32) -> Option<Vec<u8>> {
    let u32_at = |i: usize| Some(u32::from_le_bytes(wav.get(i..i + 4)?.try_into().ok()?));
    if wav.get(..4)? != b"RIFF" || wav.get(8..16)? != b"WAVEfmt " {
        return None;
    }
    let data = 20 + u32_at(16)? as usize;
    let (rate, align) = (u32_at(24)?, *wav.get(32)? as u32);
    if wav.get(20..22)? != [1, 0] || wav.get(data..data + 4)? != b"data" || align == 0 {
        return None;
    }
    let samples = wav.get(data + 8..data + 8 + u32_at(data + 4)? as usize)?;
    let silence = (rate * ms / 1000 * align) as usize;
    let size = u32::try_from(samples.len() + silence).ok()?;
    let mut out = wav[..data + 4].to_vec();
    out[4..8].copy_from_slice(&(data as u32 + size).to_le_bytes());
    out.extend(size.to_le_bytes());
    out.resize(out.len() + silence, 0);
    out.extend(samples);
    Some(out)
}
async fn play(theme: &str, event: &str) -> bool {
    match asset(theme, event) {
        Some(path) => start(path).await,
        None => false,
    }
}
#[cfg(windows)]
async fn start(path: PathBuf) -> bool {
    tokio::task::spawn_blocking(move || {
        let wave = std::fs::read(path).ok();
        wave.and_then(|wave| lead_in(&wave, LEAD_IN))
            .is_some_and(|wave| happy_bot_platform::sound::play(&wave))
    })
    .await
    .unwrap_or(false)
}
#[cfg(target_os = "linux")]
async fn start(path: PathBuf) -> bool {
    let padded = match asleep().await {
        true => std::fs::read(&path).ok().and_then(|w| lead_in(&w, LEAD_IN)),
        false => None,
    };
    for player in ["pw-play", "paplay", "aplay"] {
        let Ok(mut cmd) = process::command(player) else {
            continue;
        };
        let played = match &padded {
            // paplay and aplay read standard input when given no file.
            Some(wav) if player == "pw-play" => process::run(cmd.arg("-"), wav, 65536, 5).await,
            Some(wav) => process::run(&mut cmd, wav, 65536, 5).await,
            None => process::run(cmd.arg(&path), &[], 65536, 4).await,
        };
        if played.is_ok_and(|out| out.success) {
            return true;
        }
    }
    false
}
fn choice<'a>(ui: &'a Ui, event: &str) -> Option<&'a str> {
    let sound = ui.event_sounds.as_ref()?.get(event)?;
    if sound.enabled != Some(true) {
        return None;
    }
    sound.theme.as_deref()
}
/// Play the chosen cue for a caller that already holds `AUDIO`, such as the
/// voice listener's "ready" tone, which must finish before recording starts.
pub(super) async fn cue_held(ui: &Ui, event: &str) {
    if let Some(theme) = choice(ui, event) {
        play(theme, event).await;
    }
}
/// Plays the chosen cue. A computer without a desktop stays silent (`always_on`).
pub(super) async fn cue(ui: &Ui, event: &str) {
    if super::always_on::on() {
        return;
    }
    if let Some(theme) = choice(ui, event) {
        let _lock = AUDIO.lock().await;
        play(theme, event).await;
    }
}
pub(super) async fn route(s: &Session, r: &Input) -> Result {
    let event = r.arg("event").to_owned();
    if !EVENTS.contains(&event.as_str()) {
        return Err(Fault::invalid("Unknown sound event."));
    }
    if r.path == "/sound/preview" {
        let theme = r.arg("theme");
        if !THEMES.contains(&theme) {
            return Err(Fault::invalid("Choose a listed theme."));
        }
        let _lock = AUDIO.try_lock().map_err(|_| {
            Fault::new(
                "busy",
                "Finish audio input or playback before previewing another sound.",
            )
        })?;
        if !play(theme, &event).await {
            return Err(Fault::new(
                "audio_unavailable",
                if cfg!(windows) {
                    "Could not play this sound. Check the audio output."
                } else {
                    "Could not play this sound. Check the audio output and that pw-play, paplay or aplay is available."
                },
            ));
        }
    } else if let Some(theme) = choice(&s.settings().value.ui, &event).map(str::to_owned)
        && let Ok(guard) = AUDIO.try_lock()
    {
        tokio::spawn(async move {
            let _guard = guard;
            play(&theme, &event).await;
        });
    }
    Ok(api::ok())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn included() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../desktop/plasmoid/contents/sounds");
        for theme in THEMES {
            for event in EVENTS {
                let file = root.join(theme).join(format!("{event}.wav"));
                assert_eq!(&std::fs::read(file).unwrap()[..4], b"RIFF");
            }
        }
        assert!(asset("../pip", "alarm").is_none());
        assert!(asset("pip", "../open").is_none());
    }
    #[test]
    fn lead_in_pads_with_silence() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../desktop/plasmoid/contents/sounds");
        let wav = std::fs::read(root.join("pip/open.wav")).unwrap();
        let out = lead_in(&wav, 500).unwrap();
        // 24 kHz mono 16-bit: half a second is 24000 bytes.
        assert_eq!(out.len(), wav.len() + 24000);
        assert_eq!(&out[..4], b"RIFF");
        assert_eq!(
            u32::from_le_bytes(out[4..8].try_into().unwrap()) as usize,
            out.len() - 8
        );
        assert_eq!(&out[36..40], b"data");
        assert_eq!(
            u32::from_le_bytes(out[40..44].try_into().unwrap()) as usize,
            out.len() - 44
        );
        assert!(out[44..44 + 24000].iter().all(|&b| b == 0));
        assert_eq!(&out[44 + 24000..], &wav[44..]);
        assert!(lead_in(b"RIFF\0\0\0\0WAVE", 500).is_none());
    }
}
