//! Play only the installed cue named by the active mascot settings.
//!
//! `AUDIO` serializes cues and previews with voice recording: the listener
//! holds it while it records (`speech::listen`), so `/sound/play` stays quiet
//! and a preview reports busy meanwhile.
use super::{
    Session,
    api::{self, Fault, Input, Result},
    platform, process,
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
async fn play(theme: &str, event: &str) -> bool {
    let Some(path) = asset(theme, event) else {
        return false;
    };
    for player in ["pw-play", "paplay", "aplay"] {
        if let Ok(mut cmd) = process::command(player)
            && process::run(cmd.arg(&path), &[], 65536, 4)
                .await
                .is_ok_and(|out| out.success)
        {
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
pub(super) async fn cue(ui: &Ui, event: &str) {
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
                "Could not play this sound. Check the audio output and that pw-play, paplay or aplay is available.",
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
}
