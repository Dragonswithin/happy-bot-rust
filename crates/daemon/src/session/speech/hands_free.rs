//! Hands-free: "Hey Happy Bot", then a spoken back-and-forth, ported from the
//! reference `hands_free.py` and `hands_free_routes.py`.
//!
//! While `voice.hands_free` is on and the wake word listener is installed,
//! `HandsFree::apply` keeps a `wake::WakeListener` running; otherwise it stops
//! it, which closes the microphone. It runs at daemon start, after every
//! settings save and after the switch below.
//!
//! When the phrase is heard, `converse` runs on its own thread: listen with
//! voice typing (`listen::Listener`), send the words to the daemon's own
//! `POST /ask` like a typed request (kept in the history), decline any step
//! that needs approval because nobody is at the keyboard, read the answer
//! aloud (`reader::Reader`) and wait for it, then listen again for a
//! follow-up, up to `MAX_TURNS`. It ends on silence, a `STOP_WORDS` phrase,
//! the microphone pressed again, `stop`, or hands-free switched off. Wakes are
//! ignored while a conversation or a reading is going on.
//!
//! Routes: `GET /voice/hands-free` (the view below), `POST /voice/hands-free`
//! `{"on"}` (switching on installs the listener in the background, then saves
//! the setting; voice typing must be enabled first) and
//! `POST /voice/hands-free/stop`. The install job's state is
//! `{"state": idle|working|done|failed, "step", "error"}` as the reference.
use super::{Speech, listen::Context, wake};
use crate::session::{
    Session,
    api::{Fault, Result},
};
use regex::Regex;
use serde_json::{Value, json};
use std::{
    io::{BufRead, BufReader},
    sync::{
        LazyLock, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

const MAX_TURNS: usize = 10;
const SPEAK_LIMIT: Duration = Duration::from_secs(300);
const ASK_SECONDS: u64 = 900;
static STOP_WORDS: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)^(stop|cancel|never ?mind|that'?s all|that is all|goodbye|bye|thanks?,? that'?s all|no thanks?|nothing)\W*$").unwrap()
});

pub(super) struct HandsFree {
    listener: Mutex<Option<wake::WakeListener>>,
    ending: AtomicBool,
    talking: AtomicBool,
    problem: Mutex<String>,
    job: Mutex<Value>,
}
impl Default for HandsFree {
    fn default() -> Self {
        Self {
            listener: Mutex::default(),
            ending: AtomicBool::new(false),
            talking: AtomicBool::new(false),
            problem: Mutex::default(),
            job: Mutex::new(json!({"state":"idle","step":"","error":""})),
        }
    }
}
impl HandsFree {
    /// Listen for the wake word exactly while the setting is on and the
    /// listener is installed. Blocks while a listener stops.
    pub fn apply(&self, speech: &'static Speech) {
        let Some(session) = speech.session.upgrade() else {
            return;
        };
        let Ok(profile) = session.settings.as_ref() else {
            return;
        };
        let wanted = profile.read().value.voice.hands_free && wake::ready();
        let mut current = self.listener.lock().unwrap();
        if wanted && current.is_none() {
            let started = wake::WakeListener::start(
                Box::new(move || speech.hands_free.on_wake(speech)),
                Box::new(move || speech.hands_free.busy(speech)),
            );
            match started {
                Ok(listener) => {
                    *current = Some(listener);
                    self.problem.lock().unwrap().clear();
                }
                Err(e) => *self.problem.lock().unwrap() = e.message,
            }
        } else if !wanted && let Some(listener) = current.take() {
            listener.stop();
        }
    }
    fn busy(&self, speech: &Speech) -> bool {
        self.talking.load(Ordering::SeqCst) || speech.reader.playing()
    }
    fn on_wake(&self, speech: &'static Speech) {
        if self.busy(speech) {
            return;
        }
        self.talking.store(true, Ordering::SeqCst);
        std::thread::spawn(move || speech.hands_free.converse(speech));
    }
    /// End the conversation now: the listening and the reading stop.
    pub fn stop(&self, speech: &Speech) {
        self.ending.store(true, Ordering::SeqCst);
        speech.listener.stop(true);
        speech.reader.stop(None);
    }
    pub fn close(&self, speech: &Speech) {
        self.stop(speech);
        if let Some(listener) = self.listener.lock().unwrap().take() {
            listener.stop();
        }
    }
    /// Listen, ask, speak, and again for a follow-up; what the user said.
    fn converse(&self, speech: &'static Speech) -> Vec<String> {
        self.ending.store(false, Ordering::SeqCst);
        self.talking.store(true, Ordering::SeqCst);
        let mut said = Vec::new();
        let mut conversation = String::new();
        for _ in 0..MAX_TURNS {
            if self.ending.load(Ordering::SeqCst) {
                break;
            }
            let text = self.listen(speech);
            if text.is_empty() || STOP_WORDS.is_match(text.trim()) {
                break;
            }
            said.push(text.clone());
            let Some(session) = speech.session.upgrade() else {
                break;
            };
            let answer = match ask(&session, &text, &conversation) {
                Ok((answer, id)) => {
                    conversation = id;
                    answer
                }
                Err(e) => {
                    eprintln!("A hands-free conversation failed: {}", e.message);
                    break;
                }
            };
            if self.ending.load(Ordering::SeqCst) {
                break;
            }
            self.speak(speech, &session, &answer);
        }
        self.talking.store(false, Ordering::SeqCst);
        said
    }
    fn listen(&self, speech: &'static Speech) -> String {
        let Some(session) = speech.session.upgrade() else {
            return String::new();
        };
        let settings = session.settings();
        let heard = speech.listener.listen(&Context {
            voice: &settings.value.voice,
            local_only: settings.value.agent.local_only,
            ui: &settings.value.ui,
            handle: &speech.handle,
            capture: &|on| speech.capture(on),
        });
        match heard {
            Ok(v) if v["discarded"] != true => v["text"].as_str().unwrap_or_default().trim().into(),
            Ok(_) => String::new(),
            Err(e) => {
                if e.code != "no_speech" {
                    *self.problem.lock().unwrap() = e.message;
                }
                String::new()
            }
        }
    }
    fn speak(&self, speech: &Speech, session: &Session, text: &str) {
        let Ok(job) = speech
            .reader
            .start(&json!(text), &session.settings().value.voice)
        else {
            return;
        };
        let deadline = Instant::now() + SPEAK_LIMIT;
        while speech.reader.status(&job)["playing"] == true
            && !self.ending.load(Ordering::SeqCst)
            && Instant::now() < deadline
        {
            std::thread::sleep(Duration::from_millis(200));
        }
    }
    pub fn view(&self, session: &Session) -> Value {
        json!({"ok":true,"on":session.settings().value.voice.hands_free,"installed":wake::ready(),
            "listening":self.listener.lock().unwrap().is_some(),
            "talking":self.talking.load(Ordering::SeqCst),
            "job":self.job.lock().unwrap().clone(),
            "problem":self.problem.lock().unwrap().clone()})
    }
    fn set_job(&self, changes: Value) {
        let mut job = self.job.lock().unwrap();
        for (k, v) in changes.as_object().into_iter().flatten() {
            job[k] = v.clone();
        }
    }
    /// Install the wake word listener in the background, then switch on.
    pub fn start_setup(&self, speech: &'static Speech, local_only: bool) -> Result<()> {
        {
            let mut job = self.job.lock().unwrap();
            if job["state"] == "working" {
                return Err(Fault::invalid("Hands-free is already being set up."));
            }
            *job = json!({"state":"working","step":"","error":""});
        }
        std::thread::spawn(move || {
            let me = &speech.hands_free;
            let result = wake::install(&|step| me.set_job(json!({"step":step})), local_only)
                .and_then(|()| me.switch(speech, true));
            match result {
                Ok(()) => me.set_job(json!({"state":"done","step":""})),
                Err(e) => me.set_job(json!({"state":"failed","step":"","error":e.message})),
            }
        });
        Ok(())
    }
    /// Save `voice.hands_free` and start or stop listening to match.
    pub fn switch(&self, speech: &'static Speech, on: bool) -> Result<()> {
        let session = speech
            .session
            .upgrade()
            .ok_or_else(|| Fault::failed("Happy Bot is stopping."))?;
        session.profile().change(|v| {
            v["voice"]["hands_free"] = on.into();
            Ok(())
        })?;
        self.apply(speech);
        Ok(())
    }
}

/// One request to the daemon's own `/ask`: `(answer, conversation id)`.
fn ask(session: &Session, message: &str, conversation: &str) -> Result<(String, String)> {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .proxy(None)
        .max_redirects(0)
        .http_status_as_error(false)
        .timeout_global(Some(Duration::from_secs(ASK_SECONDS)))
        .build()
        .into();
    let bearer = format!("Bearer {}", session.token);
    let failed = |_| Fault::failed("The assistant could not be asked.");
    let mut reply = agent
        .post(format!("{}/ask", session.state.base_url))
        .header("Authorization", &bearer)
        .header("Content-Type", "application/json")
        .send(json!({"message":message,"conversation_id":conversation}).to_string())
        .map_err(failed)?;
    let mut conversation = conversation.to_owned();
    let (mut answer, mut declined) = (String::new(), false);
    for line in BufReader::new(reply.body_mut().as_reader()).lines() {
        let Ok(line) = line else { break };
        let Some(data) = line.trim().strip_prefix("data:") else {
            continue;
        };
        let Ok(event) = serde_json::from_str::<Value>(data) else {
            continue;
        };
        match event["type"].as_str() {
            Some("start") => {
                if let Some(id) = event["conversation_id"].as_str().filter(|s| !s.is_empty()) {
                    conversation = id.into();
                }
            }
            Some("text_delta") => answer.push_str(event["text"].as_str().unwrap_or_default()),
            Some("approval_required") => {
                declined = true;
                let _ = agent
                    .post(format!("{}/approve", session.state.base_url))
                    .header("Authorization", &bearer)
                    .header("Content-Type", "application/json")
                    .send(json!({"id":event["id"],"decision":"deny"}).to_string());
            }
            Some("error") => {
                answer.push(' ');
                answer.push_str(event["message"].as_str().unwrap_or_default());
            }
            _ => {}
        }
    }
    let mut text = answer.trim().to_owned();
    if text.is_empty() {
        text = "Done.".into();
    }
    if declined {
        text += " One step needed your approval, so I did not do it; do it at the computer.";
    }
    Ok((text, conversation))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn stop_words_end_a_conversation() {
        for said in [
            "Stop.",
            "never mind",
            "That's all!",
            "thanks, that's all",
            "no thanks",
            "Bye",
        ] {
            assert!(STOP_WORDS.is_match(said), "{said}");
        }
        for said in ["stop the music", "what is nothing"] {
            assert!(!STOP_WORDS.is_match(said), "{said}");
        }
    }
}
