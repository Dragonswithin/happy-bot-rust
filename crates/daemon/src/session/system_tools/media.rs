//! Media players and music files, ported from Happy Bot KDE `tools/media.py`.
//!
//! `now_playing` and `seek_media` read MPRIS over the shared session bus
//! (`bus::proxy`); play, pause and skip stay in `controls` as
//! `media_control`. A seek reads the player's position back and reports a
//! player that does not publish one instead of claiming the jump.
//!
//! Music is found by path words under the user's Music folder (at most 500
//! tracks, hidden folders skipped) on a blocking thread. `play_music` writes
//! a temporary `.m3u` in Happy Bot's private runtime folder and opens it with
//! the desktop's default player through `actions::launch`. `make_playlist`
//! saves `Music/Playlists/<name>.m3u` through `documents::commit`, which
//! refuses to replace a file and records `file_created` for undo.
//!
//! `download_media` runs the user's `yt-dlp` into Downloads. Every output
//! line that is not a saved file is shown under the step as a `tool_progress`
//! event (`tools::tool_progress`, at most one a second, as the reference's
//! throttle does) and the last five are kept for a failure message. Dropping
//! the turn (Stop) kills its process group.
//! Each saved file up to the document undo limit is journalled as
//! `file_created`; larger files are reported as not undoable.
use super::{Fault, Result, Value, variant};
use crate::session::{actions, api, assistant::Turn, bus, documents, platform, store, tools, undo};
use happy_bot_platform::DesktopPlatform;
use serde_json::json;
use std::{
    collections::BTreeMap,
    io::Write,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

pub(super) const NAMES: &[&str] = &[
    "now_playing",
    "seek_media",
    "play_music",
    "make_playlist",
    "download_media",
];
const PREFIX: &str = "org.mpris.MediaPlayer2.";
const PATH: &str = "/org/mpris/MediaPlayer2";
const PLAYER: &str = "org.mpris.MediaPlayer2.Player";
const AUDIO: &[&str] = &["mp3", "flac", "ogg", "opus", "m4a", "wav", "aac", "wma"];
const MAX_TRACKS: usize = 500;
/// The shortest time between two download progress lines shown in the chat.
const PROGRESS_INTERVAL: Duration = Duration::from_secs(1);

async fn players() -> Result<Vec<String>> {
    let mut names: Vec<String> = bus::proxy(
        "org.freedesktop.DBus",
        "/org/freedesktop/DBus",
        "org.freedesktop.DBus",
    )
    .await?
    .call("ListNames", &())
    .await
    .map_err(bus::unavailable)?;
    names.retain(|n| n.starts_with(PREFIX));
    names.sort();
    Ok(names)
}
fn short(name: &str) -> &str {
    name.strip_prefix(PREFIX).unwrap_or(name)
}
async fn state(name: &str) -> Result<Value> {
    let all: BTreeMap<String, zbus::zvariant::OwnedValue> =
        bus::proxy(name, PATH, "org.freedesktop.DBus.Properties")
            .await?
            .call("GetAll", &(PLAYER,))
            .await
            .map_err(bus::unavailable)?;
    Ok(Value::Object(
        all.iter().map(|(k, v)| (k.clone(), variant(v))).collect(),
    ))
}
fn clock(microseconds: &Value) -> String {
    match microseconds.as_f64() {
        Some(us) if us >= 0. => {
            let s = (us / 1e6) as u64;
            format!("{}:{:02}", s / 60, s % 60)
        }
        _ => "?".into(),
    }
}
/// One line for a player: status, title, artist, album and position.
fn describe(name: &str, state: &Value) -> String {
    let meta = &state["Metadata"];
    let mut parts = vec![format!(
        "{}: {}",
        short(name),
        state["PlaybackStatus"].as_str().unwrap_or("unknown")
    )];
    if let Some(t) = meta["xesam:title"].as_str().filter(|s| !s.is_empty()) {
        parts.push(format!("\"{t}\""))
    }
    let artists: Vec<String> = match &meta["xesam:artist"] {
        Value::Array(a) => a
            .iter()
            .map(|v| v.as_str().map_or_else(|| v.to_string(), str::to_owned))
            .collect(),
        Value::String(s) if !s.is_empty() => vec![s.clone()],
        _ => vec![],
    };
    if !artists.is_empty() {
        parts.push(format!("by {}", artists.join(", ")))
    }
    if let Some(a) = meta["xesam:album"].as_str().filter(|s| !s.is_empty()) {
        parts.push(format!("from {a}"))
    }
    if meta["mpris:length"].as_f64().is_some_and(|v| v != 0.) {
        parts.push(format!(
            "at {} of {}",
            clock(&state["Position"]),
            clock(&meta["mpris:length"])
        ))
    }
    parts.join(" ")
}
/// Every player as values, for a remote: what it plays, where it is and what it can do.
/// Times are in seconds. `cover` is the address that the player gave.
pub(in crate::session) async fn players_now() -> Result<Vec<Value>> {
    let mut all = vec![];
    for name in players().await? {
        let Ok(now) = state(&name).await else {
            continue;
        };
        let meta = &now["Metadata"];
        let seconds = |v: &Value| v.as_f64().filter(|v| *v >= 0.).map(|v| v / 1e6);
        let artist = match &meta["xesam:artist"] {
            Value::Array(names) => names
                .iter()
                .filter_map(Value::as_str)
                .collect::<Vec<_>>()
                .join(", "),
            other => other.as_str().unwrap_or_default().to_owned(),
        };
        let can = |key: &str| now[key] != false;
        all.push(json!({"player":short(&name),"state":now["PlaybackStatus"],
            "title":meta["xesam:title"].as_str(),"artist":artist,"album":meta["xesam:album"].as_str(),
            "position":seconds(&now["Position"]),"length":seconds(&meta["mpris:length"]).filter(|s| *s > 0.),
            "cover":meta["mpris:artUrl"].as_str(),"can_seek":can("CanSeek"),
            "can_next":can("CanGoNext"),"can_previous":can("CanGoPrevious")}));
    }
    // What plays comes first.
    all.sort_by_key(|p| p["state"] != "Playing");
    Ok(all)
}
async fn now_playing() -> Result<String> {
    let names = players().await?;
    if names.is_empty() {
        return Ok("No media player is running.".into());
    }
    let mut lines = vec![];
    for name in names {
        lines.push(match state(&name).await {
            Ok(s) => describe(&name, &s),
            Err(e) => format!("{}: not answering ({})", short(&name), e.message),
        })
    }
    Ok(lines.join("\n"))
}
async fn seek(args: &Value) -> Result<String> {
    let target = args["position_seconds"]
        .as_f64()
        .filter(|v| *v >= 0. && !args["position_seconds"].is_boolean())
        .ok_or_else(|| {
            Fault::invalid(
                "'position_seconds' must be a number of seconds from the start, 0 or more.",
            )
        })?;
    let names = players().await?;
    if names.is_empty() {
        return Err(Fault::missing("No media player is running."));
    }
    let wanted = args["player"].as_str().unwrap_or_default().to_lowercase();
    let player = names
        .iter()
        .find(|n| n.to_lowercase().contains(&wanted))
        .ok_or_else(|| {
            Fault::missing(format!(
                "No running player matches '{wanted}'. Running: {}",
                names
                    .iter()
                    .map(|n| short(n))
                    .collect::<Vec<_>>()
                    .join(", ")
            ))
        })?;
    let before = state(player).await?;
    let wanted_us = (target * 1e6) as i64;
    let offset = wanted_us - before["Position"].as_i64().unwrap_or_default();
    bus::proxy(player, PATH, PLAYER)
        .await?
        .call::<_, _, ()>("Seek", &(offset,))
        .await
        .map_err(|_| Fault::failed("The player refused to seek."))?;
    let label = clock(&json!(wanted_us));
    let after = state(player).await.ok();
    match after.as_ref().and_then(|s| s["Position"].as_i64()) {
        Some(now) if (now - wanted_us).abs() <= 3_000_000 => {
            Ok(format!("Moved {} to {label}.", short(player)))
        }
        Some(now) => Err(Fault::failed(format!(
            "{} reports {} after the seek to {label}.",
            short(player),
            clock(&json!(now))
        ))),
        None => Ok(format!(
            "Asked {} to move to {label}. It does not report its position.",
            short(player)
        )),
    }
}

fn music_folder() -> PathBuf {
    platform::Native
        .folders(&BTreeMap::new())
        .remove("Music")
        .map(PathBuf::from)
        .unwrap_or_else(|| platform::home().join("Music"))
}
/// Audio files under `folder` whose relative path contains every word.
fn matches(words: &[String], folder: &Path) -> Vec<PathBuf> {
    let mut found = vec![];
    let mut pending = vec![folder.to_owned()];
    'walk: while let Some(dir) = pending.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        let mut entries: Vec<_> = entries.flatten().collect();
        entries.sort_by_key(|e| e.file_name());
        for e in entries {
            let Ok(kind) = e.file_type() else { continue };
            let path = e.path();
            if kind.is_dir() {
                if !e.file_name().to_string_lossy().starts_with('.') {
                    pending.push(path)
                }
                continue;
            }
            let audio = path
                .extension()
                .and_then(|x| x.to_str())
                .is_some_and(|x| AUDIO.contains(&x.to_lowercase().as_str()));
            let relative = path
                .strip_prefix(folder)
                .unwrap_or(&path)
                .to_string_lossy()
                .to_lowercase();
            if audio && words.iter().all(|w| relative.contains(w.as_str())) {
                found.push(path);
                if found.len() >= MAX_TRACKS {
                    break 'walk;
                }
            }
        }
    }
    found.sort();
    found
}
fn playlist(tracks: &[PathBuf]) -> String {
    let mut text = String::from("#EXTM3U\n");
    for t in tracks {
        text.push_str(&t.to_string_lossy());
        text.push('\n')
    }
    text
}
fn query(text: &str) -> Vec<String> {
    text.to_lowercase()
        .split_whitespace()
        .map(str::to_owned)
        .collect()
}
async fn play(args: &Value) -> Result<String> {
    let words = query(args["query"].as_str().unwrap_or_default());
    if words.is_empty() {
        return Err(Fault::invalid(
            "'query' is required: an artist, album, song or folder name.",
        ));
    }
    let folder = music_folder();
    let (w, f) = (words.clone(), folder.clone());
    let tracks = api::blocking(move || Ok(matches(&w, &f))).await?;
    let said = words.join(" ");
    if tracks.is_empty() {
        return Ok(format!(
            "Nothing in {} matches '{said}'. A music service can be connected as a tool.",
            folder.display()
        ));
    }
    let list = playlist(&tracks);
    let file = api::blocking(move || {
        let root = platform::runtime_root();
        store::mkdir(&root).map_err(|_| store::storage())?;
        let mut file = tempfile::Builder::new()
            .prefix("playlist-")
            .suffix(".m3u")
            .tempfile_in(&root)
            .map_err(|_| store::storage())?;
        file.write_all(list.as_bytes())
            .map_err(|_| store::storage())?;
        let (_, path) = file.keep().map_err(|_| store::storage())?;
        Ok(path)
    })
    .await?;
    let opener = platform::files::desktop_opener(&file.to_string_lossy())?;
    actions::launch(opener).await?;
    Ok(format!(
        "Playing {} track(s) matching '{said}', starting with {}.",
        tracks.len(),
        tracks[0].file_name().unwrap_or_default().to_string_lossy()
    ))
}
fn playlist_name(name: &str) -> String {
    let kept: String = name
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, ' ' | '_' | '-'))
        .collect();
    let kept = kept.trim();
    if kept.is_empty() {
        "playlist".into()
    } else {
        kept.into()
    }
}
async fn make_playlist(args: &Value) -> Result<String> {
    let name = args["name"].as_str().unwrap_or_default().trim().to_owned();
    let queries: Vec<Vec<String>> = args["include"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|v| v.as_str().map_or_else(|| v.to_string(), str::to_owned))
        .filter(|s| !s.trim().is_empty())
        .map(|s| query(&s))
        .collect();
    if name.is_empty() || queries.is_empty() {
        return Err(Fault::invalid(
            "Give a 'name' and 'include': a list of artists, albums, songs or folders.",
        ));
    }
    crate::session::tools::gate::commit(move || {
        let folder = music_folder();
        let mut tracks: Vec<PathBuf> = vec![];
        for words in &queries {
            for t in matches(words, &folder) {
                if !tracks.contains(&t) {
                    tracks.push(t)
                }
            }
        }
        if tracks.is_empty() {
            return Err(Fault::missing(format!(
                "Nothing in {} matches; check the names with list_directory.",
                folder.display()
            )));
        }
        let path = folder
            .join("Playlists")
            .join(format!("{}.m3u", playlist_name(&name)));
        if path.exists() || path.is_symlink() {
            return Err(Fault::new(
                "conflict",
                format!(
                    "{} already exists. Choose another playlist name.",
                    path.display()
                ),
            ));
        }
        let _lock = documents::EDIT.lock().map_err(|_| store::storage())?;
        let summary = format!("Created {}", path.display());
        documents::commit(
            &path,
            None,
            playlist(&tracks).as_bytes(),
            Some(("make_playlist", &summary)),
        )?;
        Ok(format!(
            "Saved the playlist {} with {} tracks.",
            path.display(),
            tracks.len()
        ))
    })
    .await
}

pub(super) async fn download(turn: &mut Turn, args: &Value) -> Result<String> {
    let url = args["url"].as_str().unwrap_or_default().trim();
    let valid = ["http://", "https://"]
        .iter()
        .any(|p| url.len() > p.len() && url.starts_with(p))
        && !url.chars().any(char::is_whitespace);
    if !valid {
        return Err(Fault::invalid("'url' must be an http(s) web address."));
    }
    let program = platform::files::program("yt-dlp").ok_or_else(|| {
        Fault::new(
            "unavailable",
            "yt-dlp is not installed, so media cannot be downloaded.",
        )
    })?;
    let folder = PathBuf::from(
        platform::Native
            .folders(&BTreeMap::new())
            .remove("Downloads")
            .unwrap_or_default(),
    );
    let mut cmd = tokio::process::Command::new(program);
    cmd.args(["--no-playlist", "--newline", "--restrict-filenames", "-P"])
        .arg(&folder)
        .args(["--print", "after_move:filepath", "-o", "%(title)s.%(ext)s"]);
    if args["audio_only"] == true {
        cmd.args(["-x", "--audio-format", "mp3"]);
    }
    cmd.args(["--", url]);
    let mut saved = vec![];
    let mut tail: Vec<String> = vec![];
    let (lines, mut shown) = tokio::sync::mpsc::unbounded_channel::<String>();
    let ok = {
        let work = super::stream(cmd, 3 * 60 * 60, |line| {
            let line = line.trim().to_owned();
            if line.starts_with(&*folder.to_string_lossy()) && Path::new(&line).exists() {
                saved.push(line)
            } else if !line.is_empty() {
                let _ = lines.send(line.clone());
                tail.push(line);
                if tail.len() > 5 {
                    tail.remove(0);
                }
            }
        });
        tokio::pin!(work);
        let mut last: Option<Instant> = None;
        loop {
            tokio::select! {
                done = &mut work => break done?,
                Some(line) = shown.recv() => {
                    if last.is_none_or(|t| t.elapsed() >= PROGRESS_INTERVAL) {
                        last = Some(Instant::now());
                        tools::tool_progress(turn, &line).await?;
                    }
                }
            }
        }
    };
    if !ok || saved.is_empty() {
        let said = tail.join(" | ");
        let start = said.len().saturating_sub(500);
        let start = (start..said.len())
            .find(|i| said.is_char_boundary(*i))
            .unwrap_or(said.len());
        return Err(Fault::failed(format!(
            "The download failed: {}",
            &said[start..]
        )));
    }
    let journal = saved.clone();
    let missed = crate::session::tools::gate::commit(move || {
        let mut missed = 0;
        for path in &journal {
            let bytes = store::bytes(Path::new(path), documents::LIMIT).ok().flatten();
            let recorded = bytes.is_some_and(|b| {
                undo::record(
                    "file_created",
                    &format!("Downloaded {path}"),
                    json!({"tool":"download_media","path":path,"before":null,"after":store::hash(&b),"backup":null}),
                )
                .is_ok()
            });
            missed += usize::from(!recorded);
        }
        Ok(missed)
    })
    .await?;
    Ok(format!(
        "Saved {}.{}",
        saved.join(", "),
        if missed > 0 {
            " Undo is not available for files larger than 16 MiB."
        } else {
            ""
        }
    ))
}

pub(in crate::session) async fn run(name: &str, args: &Value) -> Result<String> {
    match name {
        "now_playing" => now_playing().await,
        "seek_media" => seek(args).await,
        "play_music" => play(args).await,
        "make_playlist" => make_playlist(args).await,
        _ => Err(Fault::invalid("That tool is unavailable.")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn player_lines_and_music_matches() {
        let s = json!({"PlaybackStatus":"Playing","Position":61_000_000,
            "Metadata":{"xesam:title":"Song","xesam:artist":["A","B"],"xesam:album":"LP","mpris:length":180_000_000}});
        assert_eq!(
            describe("org.mpris.MediaPlayer2.vlc", &s),
            "vlc: Playing \"Song\" by A, B from LP at 1:01 of 3:00"
        );
        assert_eq!(describe("x", &json!({})), "x: unknown");
        assert_eq!(clock(&json!(-1)), "?");
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        for p in [
            "Band/One.mp3",
            "Band/cover.jpg",
            ".hidden/Band.mp3",
            "Other/Band Two.FLAC",
        ] {
            let path = root.join(p);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, b"").unwrap();
        }
        let found = matches(&["band".into()], root);
        assert_eq!(
            found,
            [root.join("Band/One.mp3"), root.join("Other/Band Two.FLAC")]
        );
        assert!(playlist(&found).starts_with("#EXTM3U\n"));
        assert_eq!(playlist_name("../My: List!"), "My List");
        assert_eq!(playlist_name("??"), "playlist");
    }
}
