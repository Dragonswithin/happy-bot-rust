//! Voice typing, Read aloud and hands-free: the daemon's `/voice/*` and
//! `/speech/*` routes, ported from the reference `speech_routes.py` and
//! `hands_free_routes.py`.
//!
//! Voice typing (`listen`, `transcribe`): `POST /voice/listen` records until
//! the user pauses and returns `{"text"}`, blocking while the user talks;
//! `/voice/stop` `{"discard"}` ends it early; `/voice/prepare` `{"size"}`
//! installs on-device dictation; `/voice/check` sends half a second of
//! silence to the saved or the page's unsaved service; `/voice/find` tries
//! the configured local model addresses, then the model services found on
//! this computer. Voice errors carry their code and the reference's status:
//! 409 `busy`, 400 `not_set_up`, 403 `local_only`, 422 `no_speech`, 503
//! `no_microphone`, otherwise 502. A failed listen other than `busy` also
//! plays the error cue.
//!
//! Read aloud (`reader`, `piper`, `dispatcher`): `POST /speech/read`
//! `{"text"}` returns a `job` that `GET /speech/status?job=` and
//! `POST /speech/stop` `{"job"}` follow and stop; `GET /speech/voices`
//! lists installed Piper voices (`?engine=piper`) or the system voice's
//! state; `GET /speech/catalog?locale=`, `POST /speech/sample` and
//! `POST /speech/piper-voices` list, play and download catalog voices; and
//! `POST /speech/setup` `{"locale"}` installs Piper and a voice, proves it
//! speaks and switches Read aloud to it. Everything that downloads is refused
//! with 403 `local_only` while Local Only is on. Errors are
//! `{"ok": false, "error", "code"}`.
//!
//! Hands-free (`hands_free`, `wake`): see `hands_free`. A paired phone's voice is in
//! `remote`; its calls come through `phone::direct`, not through these routes.
//!
//! One `Speech` per daemon holds the listener, the reader and hands-free; it
//! is created by `start` at daemon start (or by the first request) and keeps
//! a weak reference to the session. Slow work runs on Tokio's blocking pool
//! or on the engines' own threads, never on the async workers, and is not cut
//! off by the 30-second limit of `api::blocking`. `close` stops reading,
//! listening and the wake word listener at shutdown.
mod dictation;
mod dispatcher;
mod hands_free;
mod listen;
mod md5;
mod piper;
mod reader;
pub(super) mod remote;
mod spoken;
mod transcribe;
mod wake;

use super::{
    Session,
    api::{Fault, Input},
    models, packages, reply, sounds,
};
use axum::{
    body::Body,
    http::{Response, StatusCode},
};
use serde_json::{Value, json};
use std::sync::{Arc, OnceLock, Weak};
use tokio::runtime::Handle;

pub(super) struct Speech {
    reader: Arc<reader::Reader>,
    listener: listen::Listener,
    hands_free: hands_free::HandsFree,
    handle: Handle,
    session: Weak<Session>,
}
static SPEECH: OnceLock<Speech> = OnceLock::new();
fn engine(s: &Arc<Session>) -> &'static Speech {
    SPEECH.get_or_init(|| Speech {
        reader: Default::default(),
        listener: Default::default(),
        hands_free: Default::default(),
        handle: Handle::current(),
        session: Arc::downgrade(s),
    })
}
impl Speech {
    /// The icon's microphone cue.
    fn capture(&self, on: bool) {
        if let Some(s) = self.session.upgrade() {
            s.monitor.icon.publish(json!({"recording":on}));
        }
    }
}
/// Start hands-free when the user switched it on.
pub(super) async fn start(s: Arc<Session>) {
    let speech = engine(&s);
    let _ = tokio::task::spawn_blocking(move || speech.hands_free.apply(speech)).await;
}
/// Settings changed: follow `voice.hands_free`.
pub(super) fn settings_saved() {
    if let Some(speech) = SPEECH.get() {
        std::thread::spawn(move || speech.hands_free.apply(speech));
    }
}
/// Whether on-device dictation is installed (`whisper-cli` or the private
/// engine), for the setup wizard's options.
pub(super) fn local_dictation() -> bool {
    transcribe::local_speech_engine().is_some()
}
/// Stop reading, listening and the wake word listener at shutdown.
pub(super) fn close() {
    if let Some(speech) = SPEECH.get() {
        speech.reader.stop(None);
        speech.hands_free.close(speech);
    }
}

fn error(status: StatusCode, message: impl Into<String>, code: &str) -> Response<Body> {
    reply(
        status,
        json!({"ok":false,"error":message.into(),"code":code}),
    )
}
fn voice_error(e: Fault) -> Response<Body> {
    let status = match e.code {
        "busy" => StatusCode::CONFLICT,
        "not_set_up" => StatusCode::BAD_REQUEST,
        "local_only" => StatusCode::FORBIDDEN,
        "no_speech" => StatusCode::UNPROCESSABLE_ENTITY,
        "no_microphone" => StatusCode::SERVICE_UNAVAILABLE,
        _ => StatusCode::BAD_GATEWAY,
    };
    let code = match e.code {
        "busy" | "not_set_up" | "local_only" | "no_speech" | "no_microphone" => e.code,
        _ => "service",
    };
    error(status, e.message, code)
}
fn ok(body: Value) -> Response<Body> {
    reply(StatusCode::OK, body)
}
async fn off_thread<T: Send + 'static>(
    work: impl FnOnce() -> T + Send + 'static,
) -> std::result::Result<T, Response<Body>> {
    tokio::task::spawn_blocking(work).await.map_err(|_| {
        error(
            StatusCode::SERVICE_UNAVAILABLE,
            "The request ended unexpectedly. Try again.",
            "unavailable",
        )
    })
}
macro_rules! settle {
    ($e:expr) => {
        match $e {
            Ok(v) => v,
            Err(response) => return response,
        }
    };
}
fn local_only_refusal(message: &str) -> Response<Body> {
    error(StatusCode::FORBIDDEN, message, "local_only")
}

pub(super) async fn route(s: Arc<Session>, r: Input) -> Response<Body> {
    let speech = engine(&s);
    let settings = s.settings();
    let local_only = settings.value.agent.local_only;
    match (r.method.as_str(), r.path.as_str()) {
        ("POST", "/voice/listen") => {
            let session = s.clone();
            let heard = settle!(
                off_thread(move || {
                    let settings = session.settings();
                    speech.listener.listen(&listen::Context {
                        voice: &settings.value.voice,
                        local_only: settings.value.agent.local_only,
                        ui: &settings.value.ui,
                        handle: &speech.handle,
                        capture: &|on| speech.capture(on),
                    })
                })
                .await
            );
            match heard {
                Ok(mut text) => {
                    text["ok"] = true.into();
                    ok(text)
                }
                Err(e) => {
                    // A second request must not sound into an ongoing recording.
                    if e.code != "busy" {
                        sounds::cue(&settings.value.ui, "error").await;
                    }
                    voice_error(e)
                }
            }
        }
        ("POST", "/voice/stop") => {
            ok(json!({"ok":true,"was_listening":speech.listener.stop(r.body["discard"] == true)}))
        }
        ("POST", "/voice/prepare") => {
            let size = r.body["size"].as_str().unwrap_or_default().to_owned();
            match settle!(off_thread(move || dictation::prepare(&size, local_only)).await) {
                Ok(path) => ok(json!({"path":path})),
                Err(e) => error(StatusCode::BAD_REQUEST, e.message, "speech_setup"),
            }
        }
        ("POST", "/voice/check") => {
            let wanted = if r.body["voice"].is_object() {
                match transcribe::validate(&r.body["voice"], &settings.value.voice) {
                    Ok(v) => v,
                    Err(message) => return error(StatusCode::BAD_REQUEST, message, "invalid"),
                }
            } else {
                settings.value.voice.clone()
            };
            let handle = speech.handle.clone();
            let checked = settle!(
                off_thread(move || {
                    transcribe::check_service(&wanted, local_only, &|| {
                        listen::live_running(&handle)
                    })
                })
                .await
            );
            checked.map_or_else(voice_error, ok)
        }
        ("POST", "/voice/find") => {
            let known: Vec<String> = settings
                .value
                .models
                .values()
                .map(|m| m.base_url.clone())
                .collect();
            let found = settle!(off_thread(move || transcribe::find_service(&known)).await);
            let found = if found.is_empty() {
                let services = models::discover(&settings.value).await.unwrap_or_default();
                let urls: Vec<String> = services["services"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|v| v["base_url"].as_str().map(str::to_owned))
                    .collect();
                settle!(off_thread(move || transcribe::find_service(&urls)).await)
            } else {
                found
            };
            if found.is_empty() {
                return error(
                    StatusCode::NOT_FOUND,
                    "No running speech service was found. In the setup wizard's Voice typing step, choose a local Whisper model or connect a transcription service.",
                    "not_found",
                );
            }
            ok(json!({"ok":true,"base_url":found}))
        }
        ("POST", "/speech/piper-voices") => {
            if local_only {
                return local_only_refusal(
                    "Local only is on. Choose a voice file already on this computer.",
                );
            }
            let body = r.body.clone();
            let done = settle!(
                off_thread(move || -> super::api::Result {
                    let catalog = piper::catalog()?;
                    if let Some(name) = body.get("voice") {
                        Ok(json!({"path":piper::download_voice(&catalog, name, local_only)?}))
                    } else {
                        Ok(piper::voice_choices(
                            body["locale"].as_str().unwrap_or_default(),
                            &catalog,
                        ))
                    }
                })
                .await
            );
            done.map_or_else(|e| error(StatusCode::BAD_REQUEST, e.message, "speech"), ok)
        }
        ("POST", "/speech/read") => {
            match speech.reader.start(&r.body["text"], &settings.value.voice) {
                Ok(job) => ok(json!({"ok":true,"job":job})),
                Err(e) => error(StatusCode::BAD_REQUEST, e.message, "speech"),
            }
        }
        ("GET", "/speech/catalog") => {
            if local_only {
                return local_only_refusal(
                    "Local only is on, so the voice list cannot be downloaded. Use a voice file instead.",
                );
            }
            let locale = r.arg("locale").to_owned();
            let listed = settle!(
                off_thread(move || piper::catalog().map(|c| piper::voice_catalog(&locale, &c)))
                    .await
            );
            match listed {
                Ok(mut catalog) => {
                    catalog["ok"] = true.into();
                    ok(catalog)
                }
                Err(e) => error(
                    StatusCode::BAD_GATEWAY,
                    format!("The voice list could not be loaded: {}", e.message),
                    "speech",
                ),
            }
        }
        ("POST", "/speech/sample") => {
            if local_only {
                return local_only_refusal("Local only is on, so voice samples cannot be played.");
            }
            let (name, speaker) = (
                r.body["voice"].clone(),
                r.body.get("speaker").cloned().unwrap_or(json!(0)),
            );
            let reader = speech.reader.clone();
            match settle!(off_thread(move || reader.start_sample(&name, &speaker)).await) {
                Ok(job) => ok(json!({"ok":true,"job":job})),
                Err(e) => error(StatusCode::BAD_REQUEST, e.message, "speech"),
            }
        }
        ("GET", "/speech/status") => ok(speech.reader.status(r.arg("job"))),
        ("POST", "/speech/stop") => {
            speech
                .reader
                .stop(Some(r.body["job"].as_str().unwrap_or_default()));
            ok(json!({"ok":true}))
        }
        ("GET", "/speech/voices") => {
            if r.arg("engine") == "piper" {
                ok(json!({"voices":piper::installed_voices()}))
            } else {
                ok(settle!(off_thread(dispatcher::status).await))
            }
        }
        ("POST", "/speech/setup") => {
            if local_only {
                return local_only_refusal(
                    "Local only is on, so no voice can be downloaded. Choose a voice file already on this computer.",
                );
            }
            let locale = r.body["locale"].as_str().unwrap_or_default().to_owned();
            let done =
                match settle!(off_thread(move || piper::set_up_voice(&locale, local_only)).await) {
                    Ok(done) => done,
                    Err(e) => return error(StatusCode::BAD_REQUEST, e.message, "speech"),
                };
            let stored = s.profile().change(|v| {
                v["voice"]["speech_engine"] = "piper".into();
                v["voice"]["piper_model"] = done["path"].clone();
                v["voice"]["piper_speaker"] = 0.into();
                Ok(())
            });
            settings_saved();
            match stored {
                Ok(saved) => ok(
                    json!({"ok":true,"path":done["path"],"voice":done["voice"],"settings":saved.value}),
                ),
                Err(e) => error(StatusCode::BAD_REQUEST, e.message, "speech"),
            }
        }
        ("GET", "/voice/hands-free") => ok(speech.hands_free.view(&s)),
        ("POST", "/voice/hands-free") => {
            let refused = |message: String| {
                reply(StatusCode::BAD_REQUEST, json!({"ok":false,"error":message}))
            };
            if r.body["on"] == true {
                if !settings.value.voice.enabled {
                    return refused("Set up voice typing first: it hears what you ask.".into());
                }
                if let Err(e) = speech.hands_free.start_setup(speech, local_only) {
                    return refused(e.message);
                }
            } else if let Err(e) =
                settle!(off_thread(move || speech.hands_free.switch(speech, false)).await)
            {
                return refused(e.message);
            }
            ok(speech.hands_free.view(&s))
        }
        ("POST", "/voice/hands-free/stop") => {
            speech.hands_free.stop(speech);
            ok(speech.hands_free.view(&s))
        }
        _ => Fault::new("unknown", "unknown endpoint").response(),
    }
}
