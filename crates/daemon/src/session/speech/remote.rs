//! Voice for a paired phone: its recording as text, and an answer as sound it can play.
//!
//! The phone has the microphone and the speaker. `hear` takes raw 16 kHz mono 16-bit
//! samples, brings speech to the level the desktop's own recordings have and sends them
//! to the configured speech service or the on-device engine (`transcribe`). `say`
//! rewrites an answer for listening (`spoken::speakable`), cuts it into short parts and
//! returns one part as a WAV file from Piper. The phone asks for the parts in turn, so
//! playing starts early and stopping wastes little. The system voice plays only on the
//! computer's own speakers and cannot be sent.
//!
//! Nothing is recorded, played or kept on this computer: the sound of a part lives in a
//! private temporary folder until it is read. Two requests run at a time. A program is
//! ended when the phone hangs up. Faults use the voice codes of `transcribe`.
use super::{listen, reader, spoken, transcribe};
use crate::session::{
    Session,
    api::{Fault, Result},
};
use happy_bot_core::schema::{Config, InputEngine};
use regex::Regex;
use std::sync::{
    Arc, LazyLock,
    atomic::{AtomicBool, Ordering},
};
use tokio::sync::Semaphore;

/// The longest recording, in bytes: two minutes.
pub(in crate::session) const MAX_SOUND: usize = 120 * transcribe::RATE as usize * 2;
/// A tenth of a second.
const PIECE: usize = transcribe::RATE as usize / 10 * 2;
/// Below this no one is speaking into a phone.
const QUIET: f64 = 120.;
/// The first part is short, so that the voice begins soon.
const FIRST_PART: usize = 180;
const PART: usize = 600;
static ROOM: Semaphore = Semaphore::const_new(2);
/// What engines write when they heard only noise, such as `[BLANK_AUDIO]`.
static NOISE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^(\s*[\[(][^\])]*[\])]\s*[.]?)*\s*$").unwrap());

/// Whether a phone's speech can be understood here, and whether an answer can be sent
/// as sound.
pub(in crate::session) fn abilities(c: &Config) -> (bool, bool) {
    let hears = c.voice.input_engine != InputEngine::Live
        && transcribe::usable(&c.voice, c.agent.local_only, &|| Ok(false)).is_ok();
    let speaks = reader::piper_voice(&c.voice).is_ok() && reader::piper_engine().is_ok();
    (hears, speaks)
}
/// Sets the flag when the request that waits for a program is dropped.
struct EndsWith(Arc<AtomicBool>);
impl Drop for EndsWith {
    fn drop(&mut self) {
        self.0.store(true, Ordering::SeqCst);
    }
}
async fn work<T: Send + 'static>(
    job: impl FnOnce(&AtomicBool) -> Result<T> + Send + 'static,
) -> Result<T> {
    let failed = || Fault::failed("The voice could not be used. Try again.");
    let _turn = ROOM.acquire().await.map_err(|_| failed())?;
    let stop = Arc::new(AtomicBool::new(false));
    let _end = EndsWith(stop.clone());
    tokio::task::spawn_blocking(move || job(&stop))
        .await
        .map_err(|_| failed())?
}
/// The mean square of the parts of a recording in which someone speaks.
fn speech_power(sound: &[u8]) -> Option<f64> {
    let levels: Vec<f64> = sound.chunks(PIECE).map(listen::loudness).collect();
    let loudest = levels.iter().copied().fold(0., f64::max);
    if loudest < QUIET {
        return None;
    }
    let speech: Vec<f64> = levels
        .into_iter()
        .filter(|l| *l >= QUIET.max(loudest / 6.))
        .map(|l| l * l)
        .collect();
    Some(speech.iter().sum::<f64>() / speech.len() as f64)
}
pub(in crate::session) async fn hear(s: &Session, sound: Vec<u8>) -> Result<String> {
    let c = s.settings().value.clone();
    if c.voice.input_engine == InputEngine::Live {
        return Err(Fault::new(
            "not_set_up",
            "The computer's live dictation cannot listen to a phone. Choose a speech service or on-device dictation in the setup wizard's Voice typing step.",
        ));
    }
    transcribe::usable(&c.voice, c.agent.local_only, &|| Ok(false))?;
    if !sound.len().is_multiple_of(2) || sound.len() > MAX_SOUND {
        return Err(Fault::invalid(
            "Send up to two minutes of 16 kHz mono samples.",
        ));
    }
    let nothing = || Fault::new("no_speech", "Happy Bot did not hear anything.");
    let text = work(move |_| {
        let power = speech_power(&sound).ok_or_else(nothing)?;
        let file = transcribe::wav(&listen::normalize(&sound, power));
        transcribe::transcribe(&c.voice, &file, transcribe::TRANSCRIBE_SECONDS)
    })
    .await?;
    if NOISE.is_match(&text) {
        return Err(nothing());
    }
    Ok(text)
}
/// Cuts spoken text at ends of sentences, or at spaces when a sentence is very long.
fn parts(text: &str) -> Vec<String> {
    let mut parts: Vec<String> = vec![];
    let mut part = String::new();
    let mut add = |part: &mut String| {
        if !part.trim().is_empty() {
            parts.push(part.trim().to_owned());
        }
        part.clear();
        PART
    };
    let mut limit = FIRST_PART;
    let mut previous = ' ';
    for c in text.chars() {
        if c == '\n' && previous == '\n' {
            limit = add(&mut part);
            continue;
        }
        let ended = matches!(
            previous,
            '.' | '!' | '?' | '…' | ':' | ';' | '。' | '！' | '？'
        );
        let pause = c.is_whitespace() || matches!(previous, '。' | '！' | '？');
        let length = part.chars().count();
        if pause && (ended && length >= limit / 3 || length >= limit) {
            limit = add(&mut part);
        }
        part.push(c);
        previous = c;
    }
    add(&mut part);
    parts
}
/// Part `number` of `text` as a WAV file, and how many parts there are.
pub(in crate::session) async fn say(
    s: &Session,
    text: &str,
    number: usize,
) -> Result<(Vec<u8>, usize)> {
    let voice = s.settings().value.voice.clone();
    let list = parts(&spoken::speakable(text));
    let count = list.len();
    let part = list
        .into_iter()
        .nth(number)
        .ok_or_else(|| Fault::invalid("There is nothing more to read."))?;
    let sound = work(move |stop| reader::piper_sound(&part, &voice, stop)).await?;
    Ok((sound, count))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn answers_are_cut_where_a_reader_would_breathe() {
        assert_eq!(parts("Yes."), ["Yes."]);
        assert!(parts("  \n\n ").is_empty());
        let sentence = "This sentence has about fifty letters in it, count. ";
        let list = parts(&sentence.repeat(40));
        assert!(list.len() > 4 && list[0].len() < 180, "{list:?}");
        assert!(list.iter().all(|p| p.ends_with("count.") && p.len() <= 600));
        assert_eq!(list.join(" "), sentence.repeat(40).trim());
        let endless = "word ".repeat(400);
        let list = parts(&endless);
        assert!(list.len() > 3);
        assert_eq!(list.join(" "), endless.trim());
        assert_eq!(parts("First.\n\nSecond."), ["First.", "Second."]);
    }
    #[test]
    fn silence_and_noise_words_are_not_speech() {
        assert!(speech_power(&vec![0; 32000]).is_none());
        let loud: Vec<u8> = (0..16000)
            .flat_map(|i| (if i % 20 < 10 { 900i16 } else { -900 }).to_le_bytes())
            .collect();
        assert!((speech_power(&loud).unwrap() - 810_000.).abs() < 1.);
        for noise in ["", " [BLANK_AUDIO]", "(wind) [music]", "[ Silence ]."] {
            assert!(NOISE.is_match(noise), "{noise:?}");
        }
        assert!(!NOISE.is_match("Call Ana (mobile)"));
    }
}
