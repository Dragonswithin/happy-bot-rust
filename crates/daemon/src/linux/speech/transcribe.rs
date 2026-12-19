//! Speech to text for voice typing, ported from the reference `voice.py`
//! (`validate_voice`, `_usable`, `transcribe`, `check_service`,
//! `find_service`) and `dictation_setup.py`.
//!
//! Three inputs (`voice.input_engine`):
//! - `service`: any OpenAI-style `POST <base_url>/audio/transcriptions`
//!   (multipart `file`, `model`, `language`, `response_format`). The optional
//!   key goes only to that origin: no proxy and no redirects are followed.
//!   While Local Only is on, a service that is not on this computer is
//!   refused before any audio is sent.
//! - `whisper_cli`: `whisper-cli` from `PATH` or `~/.local/bin`, else the
//!   private `pywhispercpp==1.5.1` environment running `whisper_worker.py`,
//!   on a private temporary WAV in the session runtime folder.
//! - `live_dbus`: a running `org.kde.assistant.stt` service, whose phrases
//!   `listen::Listener` collects; it needs no recording here.
//!
//! `dictation::prepare` installs that engine and a model. Everything blocks; callers use a blocking thread. Errors are `Fault`s with
//! the reference's voice codes: `not_set_up`, `local_only`, `service`.
use super::packages;
use crate::linux::{
    api::{Fault, Result},
    platform, store,
};
use happy_bot_core::{
    loopback,
    schema::{InputEngine, Voice},
};
use serde_json::{Value, json};
use std::{
    path::PathBuf,
    process::{Command, Stdio},
    sync::atomic::AtomicBool,
    time::Duration,
};

pub(super) const RATE: u32 = 16000;
pub(super) const TRANSCRIBE_SECONDS: u64 = 90;
pub(super) const PACKAGE: &str = "pywhispercpp==1.5.1";
const WORKER: &str = include_str!("whisper_worker.py");

/// The settings page's unsaved `voice` fields as a complete, checked group:
/// missing keys get defaults and unknown ones are refused, with the
/// reference's messages. A `null` key keeps the saved key only for the same
/// address, as `merge_redacted` does.
pub(super) fn validate(raw: &Value, saved: &Voice) -> std::result::Result<Voice, String> {
    let Some(map) = raw.as_object() else {
        return Err("'voice' must be an object".into());
    };
    let defaults = serde_json::to_value(Voice::default()).unwrap_or_default();
    if let Some(unknown) = map.keys().find(|k| defaults.get(k.as_str()).is_none()) {
        return Err(format!("'voice': unknown setting '{unknown}'"));
    }
    let mut v = defaults;
    for (k, value) in map {
        v[k] = value.clone();
    }
    if v["api_key"].is_null() {
        v["api_key"] = if v["base_url"] == saved.base_url.as_str() {
            json!(saved.api_key)
        } else {
            json!("")
        };
    }
    for flag in ["enabled", "hands_free"] {
        if !v[flag].is_boolean() {
            return Err(format!("'voice': '{flag}' must be true or false"));
        }
    }
    for key in [
        "base_url",
        "model",
        "language",
        "dispatcher_voice",
        "piper_model",
        "whisper_model",
        "api_key",
    ] {
        let Some(text) = v[key].as_str() else {
            return Err(format!("'voice': '{key}' must be text"));
        };
        v[key] = text.trim().into();
    }
    if !matches!(
        v["input_engine"].as_str(),
        Some("service" | "whisper_cli" | "live_dbus")
    ) {
        return Err("Choose a supported speech input.".into());
    }
    if !matches!(v["speech_engine"].as_str(), Some("dispatcher" | "piper")) {
        return Err("Choose Speech Dispatcher or Piper.".into());
    }
    if !v["piper_speaker"]
        .as_i64()
        .is_some_and(|n| v["piper_speaker"].is_i64() && (0..=9999).contains(&n))
    {
        return Err("'voice': 'piper_speaker' must be a speaker number from 0".into());
    }
    let base = v["base_url"]
        .as_str()
        .unwrap_or_default()
        .trim_end_matches('/')
        .to_owned();
    v["base_url"] = base.as_str().into();
    if !base.is_empty() && !base.starts_with("http://") && !base.starts_with("https://") {
        return Err("'voice': 'base_url' must start with http:// or https://".into());
    }
    let language = v["language"].as_str().unwrap_or_default();
    if !language.is_empty()
        && !((2..=3).contains(&language.len()) && language.bytes().all(|b| b.is_ascii_lowercase()))
    {
        return Err("'voice': 'language' must be a two- or three-letter code such as en".into());
    }
    serde_json::from_value(v).map_err(|e| e.to_string())
}

fn whisper_cli() -> Option<PathBuf> {
    platform::files::program("whisper-cli").or_else(|| {
        let local = platform::home().join(".local/bin/whisper-cli");
        local.is_file().then_some(local)
    })
}
/// The on-device engine: `whisper-cli`, or the private environment's Python.
pub(super) fn local_speech_engine() -> Option<PathBuf> {
    whisper_cli().or_else(|| packages::ready(PACKAGE).then(|| packages::python(PACKAGE)))
}
/// Whether a live D-Bus speech service is running (asked on the session bus).
pub(super) type LiveCheck<'a> = &'a dyn Fn() -> Result<bool>;

pub(super) fn usable(voice: &Voice, local_only: bool, live: LiveCheck) -> Result<()> {
    match voice.input_engine {
        InputEngine::Live => {
            if !live().map_err(|e| Fault::new("service", e.message))? {
                return Err(Fault::new(
                    "not_set_up",
                    "Start your local live Whisper D-Bus service or choose another speech input.",
                ));
            }
        }
        InputEngine::Whisper => {
            if local_speech_engine().is_none() || !PathBuf::from(&voice.whisper_model).is_file() {
                return Err(Fault::new(
                    "not_set_up",
                    "In the setup wizard's Voice typing step, choose Set up on-device dictation or select an installed Whisper model.",
                ));
            }
        }
        InputEngine::Service => {
            if voice.base_url.is_empty() {
                return Err(Fault::new(
                    "not_set_up",
                    "Speech to text is not set up yet (the setup wizard's Voice typing step).",
                ));
            }
            if local_only && !loopback(&voice.base_url) {
                return Err(Fault::new(
                    "local_only",
                    "Your speech service is online, and \"Local only\" is on.",
                ));
            }
        }
    }
    Ok(())
}

/// A 16 kHz mono 16-bit WAV file of `frames`.
pub(super) fn wav(frames: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(frames.len() + 44);
    let size = frames.len() as u32;
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + size).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&RATE.to_le_bytes());
    out.extend_from_slice(&(RATE * 2).to_le_bytes());
    out.extend_from_slice(&2u16.to_le_bytes());
    out.extend_from_slice(&16u16.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&size.to_le_bytes());
    out.extend_from_slice(frames);
    out
}
fn multipart(fields: &[(&str, &str)], audio: &[u8]) -> Result<(Vec<u8>, String)> {
    let boundary = store::random_id()?;
    let mut body = Vec::new();
    for (name, value) in fields.iter().filter(|(_, v)| !v.is_empty()) {
        body.extend_from_slice(
            format!(
                "--{boundary}\r\nContent-Disposition: form-data; name=\"{name}\"\r\n\r\n{value}\r\n"
            )
            .as_bytes(),
        );
    }
    body.extend_from_slice(
        format!("--{boundary}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"speech.wav\"\r\nContent-Type: audio/wav\r\n\r\n").as_bytes(),
    );
    body.extend_from_slice(audio);
    body.extend_from_slice(format!("\r\n--{boundary}--\r\n").as_bytes());
    Ok((body, format!("multipart/form-data; boundary={boundary}")))
}
fn service_error(message: impl Into<String>) -> Fault {
    Fault::new("service", message)
}
fn local(voice: &Voice, audio: &[u8], seconds: u64) -> Result<String> {
    let runtime = platform::runtime_root();
    store::mkdir(&runtime).map_err(|_| store::storage())?;
    let recording = tempfile::Builder::new()
        .suffix(".wav")
        .tempfile_in(&runtime)
        .map_err(|_| store::storage())?;
    std::fs::write(recording.path(), audio).map_err(|_| store::storage())?;
    let engine = local_speech_engine().ok_or_else(|| {
        Fault::new(
            "not_set_up",
            "Open voice setup to install the on-device speech engine.",
        )
    })?;
    let path = recording.path().to_string_lossy().into_owned();
    let mut cmd = Command::new(&engine);
    if engine.file_name().is_some_and(|n| n == "python") {
        cmd.args([
            "-I",
            "-c",
            WORKER,
            &voice.whisper_model,
            &path,
            &voice.language,
        ]);
    } else {
        let language = if voice.language.is_empty() {
            "auto"
        } else {
            &voice.language
        };
        cmd.args([
            "-m",
            &voice.whisper_model,
            "-nt",
            "-np",
            "-l",
            language,
            "-f",
            &path,
        ]);
    }
    let output = tempfile::tempfile_in(&runtime).map_err(|_| store::storage())?;
    let mut child = std::os::unix::process::CommandExt::process_group(&mut cmd, 0)
        .stdin(Stdio::null())
        .stdout(output.try_clone().map_err(|_| store::storage())?)
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| {
            service_error(
                "whisper-cli could not transcribe the recording. Check the installation and model.",
            )
        })?;
    let ok = super::reader::wait(
        &mut child,
        &AtomicBool::new(false),
        Duration::from_secs(seconds),
    )
    .map_err(|_| {
        service_error(
            "whisper-cli could not transcribe the recording. Check the installation and model.",
        )
    })?;
    if !ok {
        return Err(service_error(
            "Whisper could not load the model or transcribe the recording.",
        ));
    }
    let mut text = String::new();
    use std::io::{Read, Seek};
    let mut output = output;
    output.rewind().map_err(|_| store::storage())?;
    output
        .take(1024 * 1024)
        .read_to_string(&mut text)
        .map_err(|_| service_error("Whisper did not answer with text."))?;
    Ok(text.trim().to_owned())
}
/// The text heard in `audio` (a WAV file's bytes).
pub(super) fn transcribe(voice: &Voice, audio: &[u8], seconds: u64) -> Result<String> {
    if voice.input_engine == InputEngine::Whisper {
        return local(voice, audio, seconds);
    }
    let (body, content_type) = multipart(
        &[
            ("model", &voice.model),
            ("language", &voice.language),
            ("response_format", "json"),
        ],
        audio,
    )?;
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .proxy(None)
        .max_redirects(0)
        .http_status_as_error(false)
        .timeout_global(Some(Duration::from_secs(seconds)))
        .build()
        .into();
    let mut request = agent
        .post(format!("{}/audio/transcriptions", voice.base_url))
        .header("Content-Type", content_type);
    if !voice.api_key.is_empty() {
        request = request.header("Authorization", format!("Bearer {}", voice.api_key));
    }
    let mut reply = request.send(&body[..]).map_err(|e| {
        service_error(format!(
            "The speech service at {} did not answer: {}",
            voice.base_url,
            match e {
                ureq::Error::Timeout(_) => "timed out".to_owned(),
                ureq::Error::Io(e) => e.to_string(),
                _ => "the connection failed".to_owned(),
            }
        ))
    })?;
    if !reply.status().is_success() {
        return Err(service_error(format!(
            "The speech service refused the recording (HTTP {}).",
            reply.status().as_u16()
        )));
    }
    let document: Value = reply
        .body_mut()
        .with_config()
        .limit(4 * 1024 * 1024)
        .read_to_vec()
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .ok_or_else(|| {
            service_error(format!(
                "The speech service at {} did not answer: the reply was not JSON",
                voice.base_url
            ))
        })?;
    document["text"]
        .as_str()
        .map(|t| t.trim().to_owned())
        .ok_or_else(|| service_error("The speech service did not answer with text."))
}
/// Send half a second of silence; `{"ok": true}` when the service answers.
pub(super) fn check_service(voice: &Voice, local_only: bool, live: LiveCheck) -> Result<Value> {
    usable(voice, local_only, live)?;
    if voice.input_engine != InputEngine::Live {
        transcribe(voice, &wav(&vec![0; RATE as usize]), 30)?;
    }
    Ok(json!({"ok":true}))
}
/// The first of `base_urls` on this computer that answers like a speech
/// service, or "".
pub(super) fn find_service(base_urls: &[String]) -> String {
    let mut seen = Vec::new();
    for url in base_urls.iter().map(|u| u.trim_end_matches('/').to_owned()) {
        if seen.contains(&url) {
            continue;
        }
        seen.push(url.clone());
        if !loopback(&url) {
            continue;
        }
        let candidate = Voice {
            base_url: url.clone(),
            ..Default::default()
        };
        if check_service(&candidate, false, &|| Ok(false)).is_ok() {
            return url;
        }
    }
    String::new()
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn defaults_refusals_and_kept_keys() {
        let saved = Voice {
            base_url: "http://127.0.0.1:9/v1".into(),
            api_key: "secret".into(),
            ..Default::default()
        };
        let kept = validate(
            &json!({"base_url":"http://127.0.0.1:9/v1","api_key":null,"model":" m "}),
            &saved,
        )
        .unwrap();
        assert_eq!(kept.api_key, "secret");
        assert_eq!(kept.model, "m");
        assert_eq!(kept.language, "en");
        let moved = validate(
            &json!({"base_url":"http://127.0.0.1:8/v1","api_key":null}),
            &saved,
        );
        assert_eq!(moved.unwrap().api_key, "");
        for (raw, message) in [
            (json!([]), "'voice' must be an object"),
            (json!({"x":1}), "'voice': unknown setting 'x'"),
            (
                json!({"enabled":"yes"}),
                "'voice': 'enabled' must be true or false",
            ),
            (json!({"model":3}), "'voice': 'model' must be text"),
            (
                json!({"input_engine":"cloud"}),
                "Choose a supported speech input.",
            ),
            (
                json!({"speech_engine":"x"}),
                "Choose Speech Dispatcher or Piper.",
            ),
            (
                json!({"base_url":"ftp://x"}),
                "'voice': 'base_url' must start with http:// or https://",
            ),
            (
                json!({"language":"EN"}),
                "'voice': 'language' must be a two- or three-letter code such as en",
            ),
            (
                json!({"piper_speaker":-1}),
                "'voice': 'piper_speaker' must be a speaker number from 0",
            ),
        ] {
            assert_eq!(validate(&raw, &saved).err().unwrap(), message);
        }
    }
    #[test]
    fn refusals_before_any_audio() {
        let none = &|| Ok(false);
        let online = Voice {
            base_url: "https://speech.example.com/v1".into(),
            ..Default::default()
        };
        assert_eq!(usable(&online, true, none).unwrap_err().code, "local_only");
        assert!(usable(&online, false, none).is_ok());
        assert_eq!(
            usable(&Voice::default(), false, none).unwrap_err().code,
            "not_set_up"
        );
        let live = Voice {
            input_engine: InputEngine::Live,
            ..Default::default()
        };
        assert_eq!(usable(&live, false, none).unwrap_err().code, "not_set_up");
        assert!(usable(&live, false, &|| Ok(true)).is_ok());
        assert_eq!(find_service(&["https://speech.example.com/v1".into()]), "");
    }
    #[test]
    fn wav_header_describes_16_khz_mono() {
        let w = wav(&[1, 0, 2, 0]);
        assert_eq!(&w[..4], b"RIFF");
        assert_eq!(&w[8..16], b"WAVEfmt ");
        assert_eq!(u32::from_le_bytes(w[24..28].try_into().unwrap()), 16000);
        assert_eq!(w.len(), 48);
    }
}
