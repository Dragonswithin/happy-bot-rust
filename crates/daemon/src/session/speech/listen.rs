//! Listening to the microphone until the user pauses, ported from the
//! reference `voice.Listener`.
//!
//! `Listener::listen` records the default microphone with `pw-record`, else
//! `parecord` or `arecord`, as 16 kHz mono 16-bit samples and judges each
//! tenth of a second by loudness: a chunk is speech when it is above
//! `SPEECH_FLOOR` and `SPEECH_FACTOR` times louder than the quietest so far.
//! It stops after `QUIET_SECONDS` of quiet following speech, when nobody spoke
//! within `WAIT_FOR_SPEECH_SECONDS`, after `MAX_SECONDS`, or on `stop` (the
//! microphone pressed again; with `discard`, Escape, nothing is sent). Only a
//! recording in which speech was heard is sent, loudness-normalized
//! (`normalize`) and encoded in memory; nothing is written to disk except the
//! private temporary file the on-device engine reads.
//!
//! One listener runs at a time; a second request gets `busy`. The recording
//! holds `sounds::AUDIO`, which also brackets the "ready" cue, so other
//! sounds wait and previews report busy. `capture` is told when audio first
//! arrives and when capture ends, so the icon's microphone cue never shows
//! for a device that never opened. `listen` blocks its (blocking-pool)
//! thread; cues and the live D-Bus input run on the daemon's runtime through
//! `handle`. The recorder runs in its own process group and is ended on
//! every exit path.
use super::transcribe::{self, RATE, TRANSCRIBE_SECONDS};
use crate::session::{
    api::{Fault, Result},
    bus, platform, sounds,
};
use futures_util::StreamExt;
use happy_bot_core::schema::{InputEngine, Ui, Voice};
use nix::{
    errno::Errno,
    poll::{PollFd, PollFlags, poll},
    sys::signal::{Signal, killpg},
    unistd::Pid,
};
use serde_json::{Value, json};
use std::{
    io::Read,
    os::{fd::AsFd, unix::process::CommandExt},
    process::{Command, Stdio},
    sync::{Mutex, MutexGuard},
    time::{Duration, Instant},
};
use tokio::runtime::Handle;

const CHUNK_SECONDS: f64 = 0.1;
const QUIET_SECONDS: f64 = 1.6;
const WAIT_FOR_SPEECH_SECONDS: f64 = 8.0;
const MAX_SECONDS: f64 = 60.0;
const MIN_SPEECH_SECONDS: f64 = 0.3;
const SPEECH_FLOOR: f64 = 500.;
const SPEECH_FACTOR: f64 = 4.0;
const TARGET_SPEECH_RMS: f64 = 3277.;
const PEAK_LIMIT: f64 = 29205.;
const STT: &str = "org.kde.assistant.stt";

fn samples(frames: &[u8]) -> impl Iterator<Item = i16> + '_ {
    frames
        .as_chunks::<2>()
        .0
        .iter()
        .map(|b| i16::from_le_bytes(*b))
}
/// The root mean square of 16-bit samples.
pub(super) fn loudness(chunk: &[u8]) -> f64 {
    let n = chunk.len() / 2;
    if n == 0 {
        return 0.;
    }
    (samples(chunk).map(|s| (s as f64).powi(2)).sum::<f64>() / n as f64).sqrt()
}
/// `frames` scaled so speech (mean square `speech_power`) reaches
/// `TARGET_SPEECH_RMS`, with no sample above `PEAK_LIMIT`.
pub(super) fn normalize(frames: &[u8], speech_power: f64) -> Vec<u8> {
    let peak = samples(frames).map(|s| (s as i32).abs()).max().unwrap_or(0);
    if frames.len() < 2 || speech_power <= 0. || peak == 0 {
        return frames.to_vec();
    }
    let gain = (TARGET_SPEECH_RMS / speech_power.sqrt()).min(PEAK_LIMIT / peak as f64);
    samples(frames)
        .flat_map(|s| ((s as f64 * gain) as i16).to_le_bytes())
        .collect()
}
fn recorder() -> Result<Command> {
    let rate = RATE.to_string();
    let choices: [(&str, Vec<String>); 3] = [
        (
            "pw-record",
            [
                "--raw",
                "--rate",
                &rate,
                "--channels",
                "1",
                "--format",
                "s16",
                "--media-category",
                "Capture",
                "--media-role",
                "Communication",
                "-",
            ]
            .map(String::from)
            .to_vec(),
        ),
        (
            "parecord",
            vec![
                "--raw".into(),
                format!("--rate={rate}"),
                "--channels=1".into(),
                "--format=s16le".into(),
            ],
        ),
        (
            "arecord",
            ["-q", "-t", "raw", "-r", &rate, "-c", "1", "-f", "S16_LE"]
                .map(String::from)
                .to_vec(),
        ),
    ];
    for (name, args) in choices {
        if let Some(program) = platform::files::program(name) {
            let args: Vec<&str> = args.iter().map(String::as_str).collect();
            return Ok(command(program, &args));
        }
    }
    Err(Fault::new(
        "no_microphone",
        "No recording program was found (pw-record, parecord or arecord).",
    ))
}
fn command(program: std::path::PathBuf, args: &[&str]) -> Command {
    let mut cmd = Command::new(program);
    cmd.args(args).process_group(0);
    cmd
}

/// Whether the live speech service is on the session bus.
pub(super) fn live_running(handle: &Handle) -> Result<bool> {
    handle.block_on(async {
        let proxy = bus::proxy(
            "org.freedesktop.DBus",
            "/org/freedesktop/DBus",
            "org.freedesktop.DBus",
        )
        .await?;
        proxy
            .call::<_, _, bool>("NameHasOwner", &(STT,))
            .await
            .map_err(bus::unavailable)
    })
}

#[derive(Default, PartialEq, Eq)]
enum Capture {
    #[default]
    Idle,
    Listening,
    Finish,
    Discard,
}
#[derive(Default)]
pub(super) struct Listener(Mutex<Capture>);
pub(super) struct Context<'a> {
    pub voice: &'a Voice,
    pub local_only: bool,
    pub ui: &'a Ui,
    pub handle: &'a Handle,
    pub capture: &'a (dyn Fn(bool) + Sync),
}
impl Listener {
    fn state(&self) -> MutexGuard<'_, Capture> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }
    /// End the recording now; with `discard` nothing is sent. False when
    /// nothing was listening.
    pub fn stop(&self, discard: bool) -> bool {
        // Observe and stop the same request. A later Stop cannot undo Escape.
        let mut state = self.state();
        if *state == Capture::Idle {
            return false;
        }
        if discard || *state == Capture::Discard {
            *state = Capture::Discard;
        } else {
            *state = Capture::Finish;
        }
        true
    }
    /// Record until a pause and return `{"text"}` (or `{"text":"",
    /// "discarded":true}`).
    pub fn listen(&self, c: &Context) -> Result<Value> {
        transcribe::usable(c.voice, c.local_only, &|| live_running(c.handle))?;
        {
            let mut state = self.state();
            if *state != Capture::Idle {
                return Err(Fault::new("busy", "Happy Bot is already listening."));
            }
            *state = Capture::Listening;
        }
        let result = self.run(c);
        if std::mem::take(&mut *self.state()) == Capture::Discard {
            Ok(Self::discarded())
        } else {
            result
        }
    }
    fn discarded() -> Value {
        json!({"text":"","discarded":true})
    }
    fn run(&self, c: &Context) -> Result<Value> {
        if c.voice.input_engine == InputEngine::Live {
            return self.live_text(c);
        }
        let command = recorder()?;
        let (frames, power) = {
            let _audio = sounds::AUDIO.blocking_lock();
            if *self.state() == Capture::Listening {
                c.handle.block_on(sounds::cue_held(c.ui, "mic_ready"));
            }
            if *self.state() != Capture::Listening {
                return Ok(Self::discarded());
            }
            self.record(command, c.capture)?
        };
        if *self.state() == Capture::Discard {
            return Ok(Self::discarded());
        }
        let ui = c.ui.clone();
        c.handle
            .spawn(async move { sounds::cue(&ui, "mic_done").await });
        let audio = transcribe::wav(&normalize(&frames, power));
        Ok(json!({"text":transcribe::transcribe(c.voice, &audio, TRANSCRIBE_SECONDS)?}))
    }
    /// Raw sound until the user pauses (or the limits), and the mean square of
    /// the chunks heard as speech.
    fn record(
        &self,
        mut command: Command,
        capture: &(dyn Fn(bool) + Sync),
    ) -> Result<(Vec<u8>, f64)> {
        let mut child = command
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| {
                Fault::new(
                    "no_microphone",
                    format!("The microphone could not be opened: {e}"),
                )
            })?;
        let mut stdout = child.stdout.take().unwrap();
        let chunk_bytes = (RATE as f64 * CHUNK_SECONDS) as usize * 2;
        let (mut frames, mut quietest, mut spoken, mut quiet) =
            (Vec::new(), f64::INFINITY, 0u32, 0u32);
        let mut speech_power = 0.;
        let started = Instant::now();
        let mut chunk = vec![0; chunk_bytes];
        while *self.state() == Capture::Listening {
            let mut filled = 0;
            let heard = spoken as f64 * CHUNK_SECONDS >= MIN_SPEECH_SECONDS - 1e-9;
            let limit = if heard {
                MAX_SECONDS
            } else {
                WAIT_FOR_SPEECH_SECONDS
            };
            while filled < chunk_bytes {
                // A stalled device may never produce the next chunk. Let the
                // recording thread own and reap the child even on cancellation.
                if *self.state() != Capture::Listening || started.elapsed().as_secs_f64() >= limit {
                    break;
                }
                let fd = PollFd::new(stdout.as_fd(), PollFlags::POLLIN);
                match poll(&mut [fd], 50u16) {
                    Ok(0) | Err(Errno::EINTR) => continue,
                    Err(_) => break,
                    Ok(_) => (),
                }
                match stdout.read(&mut chunk[filled..]) {
                    Ok(0) | Err(_) => break,
                    Ok(n) => filled += n,
                }
            }
            if filled == 0 {
                break;
            }
            // The first audio confirms that the device opened, even in silence.
            if frames.is_empty() {
                capture(true);
            }
            let piece = &chunk[..filled];
            frames.extend_from_slice(piece);
            let level = loudness(piece);
            quietest = quietest.min(level);
            if level > SPEECH_FLOOR.max(quietest * SPEECH_FACTOR) {
                spoken += 1;
                quiet = 0;
                speech_power += level * level;
            } else {
                quiet += 1;
            }
            let heard = spoken as f64 * CHUNK_SECONDS >= MIN_SPEECH_SECONDS - 1e-9;
            if (heard && quiet as f64 * CHUNK_SECONDS >= QUIET_SECONDS - 1e-9)
                || filled < chunk_bytes
            {
                break;
            }
        }
        let group = Pid::from_raw(child.id() as i32);
        let _ = killpg(group, Signal::SIGTERM);
        let grace = Instant::now() + Duration::from_secs(2);
        while child.try_wait().ok().flatten().is_none() && Instant::now() < grace {
            std::thread::sleep(Duration::from_millis(20));
        }
        let _ = killpg(group, Signal::SIGKILL);
        let _ = child.wait();
        if !frames.is_empty() {
            capture(false);
        }
        let discard = *self.state() == Capture::Discard;
        if frames.is_empty() && !discard {
            return Err(Fault::new(
                "no_microphone",
                "No sound came from the microphone.",
            ));
        }
        if (spoken as f64 * CHUNK_SECONDS) < MIN_SPEECH_SECONDS - 1e-9 && !discard {
            return Err(Fault::new("no_speech", "Happy Bot did not hear anything."));
        }
        Ok((frames, speech_power / spoken.max(1) as f64))
    }
    /// Completed phrases from the live speech service during this request.
    fn live_text(&self, c: &Context) -> Result<Value> {
        let phrases = c.handle.block_on(async {
            let conn = bus::session().await?;
            let rule = zbus::MatchRule::builder()
                .msg_type(zbus::message::Type::Signal)
                .sender(STT)
                .and_then(|b| b.interface(STT))
                .and_then(|b| b.member("TranscribedText"))
                .and_then(|b| b.path("/org/kde/assistant/stt"))
                .map_err(bus::unavailable)?
                .build();
            let mut stream = zbus::MessageStream::for_match_rule(rule, &conn, None)
                .await
                .map_err(bus::unavailable)?;
            (c.capture)(true);
            let mut phrases: Vec<String> = Vec::new();
            let started = Instant::now();
            let mut last = Instant::now();
            loop {
                if *self.state() != Capture::Listening {
                    break;
                }
                let waited = if phrases.is_empty() {
                    WAIT_FOR_SPEECH_SECONDS
                } else {
                    QUIET_SECONDS
                };
                if started.elapsed().as_secs_f64() >= MAX_SECONDS
                    || last.elapsed().as_secs_f64() > waited
                {
                    break;
                }
                if let Ok(Some(Ok(message))) =
                    tokio::time::timeout(Duration::from_millis(100), stream.next()).await
                    && let Ok(phrase) = message.body().deserialize::<String>()
                    && !phrase.trim().is_empty()
                {
                    phrases.push(phrase.trim().to_owned());
                    last = Instant::now();
                }
            }
            (c.capture)(false);
            Ok::<_, Fault>(phrases)
        })?;
        if *self.state() == Capture::Discard {
            return Ok(Self::discarded());
        }
        if phrases.is_empty() {
            return Err(Fault::new(
                "no_speech",
                "The live speech service returned no words.",
            ));
        }
        Ok(json!({"text":phrases.join(" ")}))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn stop_applies_only_to_the_current_listener_and_cannot_revoke_discard() {
        let listener = Listener::default();
        assert!(!listener.stop(true));
        assert!(*listener.state() == Capture::Idle);
        *listener.state() = Capture::Listening;
        assert!(listener.stop(false));
        assert!(*listener.state() == Capture::Finish);
        assert!(listener.stop(true));
        assert!(listener.stop(false));
        assert!(*listener.state() == Capture::Discard);
    }
    #[test]
    fn quiet_speech_is_normalized_with_a_peak_limit() {
        let quiet: Vec<u8> = [300i16, -300]
            .repeat(800)
            .iter()
            .flat_map(|s| s.to_le_bytes())
            .collect();
        let louder = normalize(&quiet, 300. * 300.);
        let level = loudness(&louder);
        assert!((level - 3276.).abs() < 2., "{level}");
        let peaky: Vec<u8> = [100i16, 20000]
            .iter()
            .flat_map(|s| s.to_le_bytes())
            .collect();
        let limited = normalize(&peaky, 100. * 100.);
        assert!(samples(&limited).all(|s| (s as f64) <= PEAK_LIMIT));
        assert_eq!(normalize(&[0, 0], 1.), vec![0, 0]);
    }
}
