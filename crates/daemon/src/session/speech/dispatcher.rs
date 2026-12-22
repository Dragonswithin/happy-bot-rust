//! The desktop's Speech Dispatcher as the "system voice", over its SSIP socket.
//!
//! The reference used the `speechd` Python bindings; this speaks the same
//! line protocol directly: `CLIENT_NAME`, `LIST OUTPUT_MODULES`, `LIST
//! SYNTHESIS_VOICES`, `GET OUTPUT_MODULE`, `SET SELF SYNTHESIS_VOICE`,
//! `SET SELF NOTIFICATION`, `SPEAK` and `CANCEL SELF`. The socket is
//! `SPEECHD_ADDRESS` (`unix_socket:<path>`) or
//! `$XDG_RUNTIME_DIR/speech-dispatcher/speechd.sock`; when nothing listens and
//! `speech-dispatcher` is installed, it is started with `--spawn` once, as the
//! bindings' autospawn does.
//!
//! `status` says whether a synthesizer (an output module other than `dummy`)
//! is installed, so the Read aloud page can explain instead of failing.
//! `speak` queues one message and waits for its END or CANCEL event, polling
//! the caller's stop flag every 100 ms; a stop sends `CANCEL SELF`, and a
//! dispatcher that never finishes is cancelled after `max(60 s, length / 3)`.
//! Everything blocks and runs on the reader's worker thread. Each call opens
//! and closes its own connection, so no state outlives it.
use crate::session::{
    api::{Fault, Result},
    platform,
};
use serde_json::{Value, json};
use std::{
    io::{BufRead, BufReader, ErrorKind, Write},
    os::unix::net::UnixStream,
    path::PathBuf,
    sync::atomic::{AtomicBool, Ordering},
    time::{Duration, Instant},
};

pub(super) const NO_SYNTHESIZER: &str = "The system voice has nothing to speak with: Speech Dispatcher has no speech synthesizer installed. Install espeak-ng from your software manager, or use Set up a voice for me.";

fn socket() -> PathBuf {
    if let Ok(address) = std::env::var("SPEECHD_ADDRESS")
        && let Some(path) = address.strip_prefix("unix_socket:")
    {
        return path.into();
    }
    std::env::var_os("XDG_RUNTIME_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| format!("/run/user/{}", platform::uid()).into())
        .join("speech-dispatcher/speechd.sock")
}
struct Client {
    reader: BufReader<UnixStream>,
    writer: UnixStream,
    /// Event codes (7xx) that arrived while a command waited for its reply.
    events: Vec<u32>,
}
fn lost(_: std::io::Error) -> Fault {
    Fault::failed("Could not ask Speech Dispatcher: the connection was lost.")
}
impl Client {
    fn open(path: &std::path::Path) -> Result<Self> {
        let stream = match UnixStream::connect(path) {
            Ok(s) => s,
            Err(_) => {
                let Some(program) = platform::files::program("speech-dispatcher") else {
                    return Err(Fault::failed(
                        "Install Speech Dispatcher to use this voice.",
                    ));
                };
                let _ = std::process::Command::new(program)
                    .arg("--spawn")
                    .stdin(std::process::Stdio::null())
                    .stdout(std::process::Stdio::null())
                    .stderr(std::process::Stdio::null())
                    .status();
                UnixStream::connect(path).map_err(|_| {
                    Fault::failed("Could not connect to Speech Dispatcher. Check its output configuration or choose Piper.")
                })?
            }
        };
        stream
            .set_read_timeout(Some(Duration::from_secs(5)))
            .map_err(lost)?;
        let mut client = Self {
            writer: stream.try_clone().map_err(lost)?,
            reader: BufReader::new(stream),
            events: Vec::new(),
        };
        client.command("SET self CLIENT_NAME user:happy-bot:main")?;
        Ok(client)
    }
    /// One reply: its code and data lines. Events seen first are queued.
    fn reply(&mut self) -> std::io::Result<(u32, Vec<String>)> {
        let mut data = Vec::new();
        loop {
            let mut line = String::new();
            if self.reader.read_line(&mut line)? == 0 {
                return Err(ErrorKind::UnexpectedEof.into());
            }
            let line = line.trim_end_matches(['\r', '\n']);
            let code: u32 = line.get(..3).and_then(|c| c.parse().ok()).unwrap_or(0);
            let last = line.as_bytes().get(3) != Some(&b'-');
            if !last {
                data.push(line[4..].to_owned());
                continue;
            }
            if (700..800).contains(&code) {
                self.events.push(code);
                data.clear();
                continue;
            }
            return Ok((code, data));
        }
    }
    fn command(&mut self, line: &str) -> Result<Vec<String>> {
        write!(self.writer, "{line}\r\n").map_err(lost)?;
        let (code, data) = self.reply().map_err(lost)?;
        if !(200..300).contains(&code) {
            return Err(Fault::failed(format!(
                "Speech Dispatcher refused the request ({code})."
            )));
        }
        Ok(data)
    }
    fn quit(mut self) {
        let _ = write!(self.writer, "QUIT\r\n");
    }
}

fn status_at(path: &std::path::Path) -> Value {
    let mut client = match Client::open(path) {
        Ok(c) => c,
        Err(e) => return json!({"ready":false,"voices":[],"problem":e.message}),
    };
    let listed = (|| -> Result<(Vec<String>, Vec<String>)> {
        let modules: Vec<String> = client
            .command("LIST OUTPUT_MODULES")?
            .into_iter()
            .filter(|m| m != "dummy")
            .collect();
        let mut voices = Vec::new();
        if !modules.is_empty() {
            for row in client.command("LIST SYNTHESIS_VOICES")? {
                let name = row.split('\t').next().unwrap_or_default().to_owned();
                if name != "dummy" && !voices.contains(&name) {
                    voices.push(name);
                }
            }
            voices.sort();
        }
        Ok((modules, voices))
    })();
    client.quit();
    match listed {
        Ok((modules, voices)) => json!({"ready":!modules.is_empty(),"voices":voices,
            "problem":if modules.is_empty(){NO_SYNTHESIZER}else{""}}),
        Err(e) => json!({"ready":false,"voices":[],"problem":e.message}),
    }
}
/// Whether the system voice can speak: `{"ready", "voices", "problem"}`.
pub(super) fn status() -> Value {
    status_at(&socket())
}
fn escape(text: &str) -> String {
    text.replace("\r\n", "\n")
        .split('\n')
        .map(|line| {
            if line.starts_with('.') {
                format!(".{line}")
            } else {
                line.to_owned()
            }
        })
        .collect::<Vec<_>>()
        .join("\r\n")
}
fn speak_at(path: &std::path::Path, text: &str, voice: &str, stop: &AtomicBool) -> Result<()> {
    let mut client = Client::open(path)?;
    let module = client.command("GET OUTPUT_MODULE")?;
    if module.first().is_none_or(|m| m == "dummy") {
        client.quit();
        return Err(Fault::failed(NO_SYNTHESIZER));
    }
    if !voice.is_empty() {
        client.command(&format!("SET self SYNTHESIS_VOICE {voice}"))?;
    }
    client.command("SET self NOTIFICATION end on")?;
    client.command("SET self NOTIFICATION cancel on")?;
    if stop.load(Ordering::SeqCst) {
        client.quit();
        return Ok(());
    }
    client.command("SPEAK")?;
    client.command(&format!("{}\r\n.", escape(text)))?;
    client.events.clear();
    client
        .writer
        .set_read_timeout(Some(Duration::from_millis(100)))
        .map_err(lost)?;
    let deadline = Instant::now() + Duration::from_secs((text.len() as u64 / 3).max(60));
    loop {
        if client.events.iter().any(|c| matches!(c, 702 | 703)) {
            client.quit();
            return Ok(());
        }
        if stop.load(Ordering::SeqCst) {
            let _ = client.command("CANCEL self");
            client.quit();
            return Ok(());
        }
        if Instant::now() > deadline {
            let _ = client.command("CANCEL self");
            client.quit();
            return Err(Fault::failed(
                "Speech Dispatcher stopped responding. Check its output module and try again.",
            ));
        }
        match client.reply() {
            Ok(_) => {}
            Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {}
            Err(e) => return Err(lost(e)),
        }
    }
}
/// Speak `text` with the system voice until it ends or `stop` is set.
pub(super) fn speak(text: &str, voice: &str, stop: &AtomicBool) -> Result<()> {
    speak_at(&socket(), text, voice, stop)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        io::{BufRead, BufReader, Write},
        os::unix::net::UnixListener,
        sync::Arc,
        thread,
    };
    /// A scripted dispatcher: answers each command and records what it got.
    fn fake(
        modules: &'static [&'static str],
    ) -> (tempfile::TempDir, thread::JoinHandle<Vec<String>>) {
        let dir = tempfile::tempdir().unwrap();
        let listener = UnixListener::bind(dir.path().join("s")).unwrap();
        let handle = thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            let mut out = stream.try_clone().unwrap();
            let mut seen = Vec::new();
            let mut speaking = false;
            for line in BufReader::new(stream).lines() {
                let line = line.unwrap();
                seen.push(line.clone());
                let reply = if speaking {
                    if line != "." {
                        continue;
                    }
                    speaking = false;
                    "225-1\r\n225 OK MESSAGE QUEUED\r\n702-1\r\n702-1\r\n702 END\r\n".to_owned()
                } else {
                    match line.as_str() {
                        "LIST OUTPUT_MODULES" => modules
                            .iter()
                            .map(|m| format!("250-{m}\r\n"))
                            .collect::<String>() + "250 OK MODULE LIST SENT\r\n",
                        "LIST SYNTHESIS_VOICES" => "249-en\tenglish\tnone\r\n249-dummy\tx\tnone\r\n249-de\tgerman\tnone\r\n249 OK VOICE LIST SENT\r\n".into(),
                        "GET OUTPUT_MODULE" => format!("251-{}\r\n251 OK GET RETURNED\r\n", modules[0]),
                        "SPEAK" => {
                            speaking = true;
                            "230 OK RECEIVING DATA\r\n".into()
                        }
                        "QUIT" => break,
                        _ => "200 OK\r\n".into(),
                    }
                };
                out.write_all(reply.as_bytes()).unwrap();
            }
            seen
        });
        (dir, handle)
    }
    #[test]
    fn status_lists_voices_or_explains_the_missing_synthesizer() {
        let (dir, server) = fake(&["dummy", "espeak-ng"]);
        let ready = status_at(&dir.path().join("s"));
        assert_eq!(
            ready,
            json!({"ready":true,"voices":["de","en"],"problem":""})
        );
        server.join().unwrap();
        let (dir, server) = fake(&["dummy"]);
        let missing = status_at(&dir.path().join("s"));
        assert_eq!(missing["ready"], false);
        assert_eq!(missing["problem"], NO_SYNTHESIZER);
        server.join().unwrap();
    }
    #[test]
    fn speaks_escaped_text_until_the_end_event() {
        let (dir, server) = fake(&["espeak-ng"]);
        let stop = Arc::new(AtomicBool::new(false));
        speak_at(&dir.path().join("s"), "Hello\n.dot", "en", &stop).unwrap();
        let seen = server.join().unwrap();
        assert!(seen.contains(&"SET self SYNTHESIS_VOICE en".to_owned()));
        assert!(seen.contains(&"..dot".to_owned()));
        let (dir, server) = fake(&["dummy"]);
        let err = speak_at(&dir.path().join("s"), "Hi", "", &stop).unwrap_err();
        assert_eq!(err.message, NO_SYNTHESIZER);
        server.join().unwrap();
    }
}
