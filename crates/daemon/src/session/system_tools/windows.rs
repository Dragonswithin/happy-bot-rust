//! Assistant tools for the devices of a Windows computer: sound devices, media
//! players and displays. `system_tools.rs` is the counterpart for Linux.
//!
//! `happy_bot_platform::windows` asks and changes Windows. The answers have the
//! layout of the Linux tools, and each change is read back before it counts as
//! done. A new display mode is kept in the undo journal (kind `display_mode`).
//! What Windows has no documented way for is not offered: choosing the default
//! sound device and setting the scale of a display.
use super::{
    api::{Fault, Result, blocking},
    assistant::Turn,
    controls::silent,
    undo,
};
use happy_bot_platform::{
    displays::{self, Display, Mode, Turn as Rotation},
    mixer::{self, Level, Side, Stream},
    outputs::{self, Output},
    players::{self, State},
};
use serde_json::{Value, json};
use std::{thread::sleep, time::Duration};

pub(super) const NAMES: &[&str] = &[
    "configure_displays",
    "list_audio_devices",
    "list_displays",
    "now_playing",
    "seek_media",
    "set_app_volume",
    "set_display_mode",
    "set_microphone_mute",
];
const ROTATIONS: &[(&str, Rotation)] = &[
    ("normal", Rotation::Landscape),
    ("left", Rotation::Portrait),
    ("inverted", Rotation::LandscapeFlipped),
    ("right", Rotation::PortraitFlipped),
];

/// Nothing here is riskier than the catalog says.
pub(super) fn danger(_: &str, _: &Value) -> bool {
    false
}
pub(super) async fn run(_: &mut Turn, name: &str, args: &Value) -> Result<String> {
    let args = args.clone();
    match name {
        "list_audio_devices" => blocking(sounds).await,
        "set_app_volume" => blocking(move || app_volume(&args)).await,
        "set_microphone_mute" => blocking(move || microphone(&args)).await,
        "now_playing" => blocking(playing).await,
        "seek_media" => blocking(move || seek(&args)).await,
        "list_displays" => blocking(|| Ok(shown(&displays::list(), &connected()?))).await,
        "configure_displays" => blocking(move || configure(&args)).await,
        "set_display_mode" => blocking(move || set_mode(&args, true)).await,
        _ => Err(Fault::invalid("That tool is unavailable.")),
    }
}
/// Reverse a change recorded by these tools. `None` leaves the kind to another owner.
pub(super) async fn reverse(kind: &str, data: &Value) -> Option<Result<String>> {
    let data = data.clone();
    owner(kind)?;
    Some(blocking(move || set_mode(&data, false)).await)
}
/// The tool whose group must be enabled to reverse `kind`.
pub(super) fn owner(kind: &str) -> Option<&'static str> {
    (kind == "display_mode").then_some("set_display_mode")
}

fn level(level: Level) -> String {
    let muted = if level.muted { ", muted" } else { "" };
    format!("{}%{muted}", level.percent)
}
fn sounds() -> Result<String> {
    let mut lines = vec![];
    for (side, title) in [(Side::Output, "Outputs"), (Side::Input, "Inputs")] {
        lines.push(format!("{title} (* is the default):"));
        let all = mixer::devices(side).map_err(|e| silent(side, &e))?;
        if all.is_empty() {
            lines.push("   none".into());
        }
        lines.extend(all.iter().map(|d| {
            let mark = if d.default { "*" } else { " " };
            format!(
                " {mark} {}  {}",
                d.name,
                d.level.map(level).unwrap_or_default()
            )
        }));
    }
    lines.push("Applications playing sound:".into());
    let all = mixer::streams().map_err(|e| silent(Side::Output, &e))?;
    if all.is_empty() {
        lines.push("  none".into());
    }
    lines.extend(
        all.iter()
            .map(|s| format!("  {}  {}", s.name, level(s.level))),
    );
    Ok(lines.join("\n"))
}
fn app_volume(args: &Value) -> Result<String> {
    let wanted = args["application"].as_str().unwrap_or_default().trim();
    if wanted.is_empty() {
        return Err(Fault::invalid("'application' is required."));
    }
    let percent = match &args["percent"] {
        Value::Null => None,
        value => Some(
            value
                .as_f64()
                .filter(|p| (0. ..=100.).contains(p))
                .ok_or_else(|| Fault::invalid("'percent' must be a number from 0 to 100."))?
                as u8,
        ),
    };
    let mute = match &args["mute"] {
        Value::Null => None,
        Value::Bool(mute) => Some(*mute),
        _ => return Err(Fault::invalid("'mute' must be true or false.")),
    };
    if percent.is_none() && mute.is_none() {
        return Err(Fault::invalid(
            "Give 'percent' (0 to 100), 'mute', or both.",
        ));
    }
    let lower = wanted.to_lowercase();
    let same = |s: &Stream| {
        s.name.to_lowercase().contains(&lower) || s.program.to_lowercase().contains(&lower)
    };
    let changed = mixer::set_streams(same, percent, mute).map_err(|e| silent(Side::Output, &e))?;
    let Some(first) = changed.first() else {
        return Err(Fault::missing(format!(
            "No application named '{wanted}' is playing sound right now."
        )));
    };
    let holds = |s: &Stream| {
        percent.is_none_or(|p| s.level.percent == p) && mute.is_none_or(|m| s.level.muted == m)
    };
    if let Some(other) = changed.iter().find(|s| !holds(s)) {
        return Err(Fault::failed(format!(
            "{} reads {} after the change.",
            other.name,
            level(other.level)
        )));
    }
    Ok(format!(
        "Set {}{}{}.",
        first.name,
        percent.map(|p| format!(" to {p}%")).unwrap_or_default(),
        match mute {
            None => "",
            Some(true) => ", muted",
            Some(false) => ", unmuted",
        }
    ))
}
fn microphone(args: &Value) -> Result<String> {
    let said = match &args["mute"] {
        Value::Bool(mute) => mute.to_string(),
        value => value.as_str().unwrap_or_default().trim().to_lowercase(),
    };
    let fault = |e| silent(Side::Input, &e);
    let mute = match said.as_str() {
        "true" => true,
        "false" => false,
        "toggle" => !mixer::level(Side::Input).map_err(fault)?.muted,
        _ => return Err(Fault::invalid("'mute' must be true, false or \"toggle\".")),
    };
    let now = mixer::set(Side::Input, None, Some(mute)).map_err(fault)?;
    if now.muted != mute {
        return Err(Fault::failed("The microphone did not change."));
    }
    Ok(format!(
        "The microphone is now {}",
        if mute { "muted." } else { "on." }
    ))
}

fn clock(seconds: Option<f64>) -> String {
    seconds.map_or("?".into(), |s| {
        format!("{}:{:02}", s as u64 / 60, s as u64 % 60)
    })
}
/// One line for a player: status, title, artist, album and position.
fn describe(name: &str, state: &State) -> String {
    let mut line = format!("{name}: {}", state.status);
    for (before, text, after) in [
        (" \"", &state.title, "\""),
        (" by ", &state.artist, ""),
        (" from ", &state.album, ""),
    ] {
        if !text.is_empty() {
            line += &format!("{before}{text}{after}");
        }
    }
    if state.length.is_some() {
        line += &format!(" at {} of {}", clock(state.position), clock(state.length));
    }
    line
}
fn all_players() -> Result<Vec<players::Player>> {
    players::players().map_err(|e| Fault::failed(format!("Windows did not name the players: {e}.")))
}
fn playing() -> Result<String> {
    let lines: Vec<String> = all_players()?
        .iter()
        .map(|p| match p.state() {
            Ok(state) => describe(&p.name, &state),
            Err(e) => format!("{}: not answering ({e})", p.name),
        })
        .collect();
    Ok(if lines.is_empty() {
        "No media player is running.".into()
    } else {
        lines.join("\n")
    })
}
fn seek(args: &Value) -> Result<String> {
    let target = args["position_seconds"]
        .as_f64()
        .filter(|v| *v >= 0.)
        .ok_or_else(|| {
            Fault::invalid(
                "'position_seconds' must be a number of seconds from the start, 0 or more.",
            )
        })?;
    let all = all_players()?;
    if all.is_empty() {
        return Err(Fault::missing("No media player is running."));
    }
    let wanted = args["player"].as_str().unwrap_or_default().to_lowercase();
    let player = all
        .iter()
        .find(|p| p.name.to_lowercase().contains(&wanted))
        .ok_or_else(|| {
            let names: Vec<_> = all.iter().map(|p| p.name.as_str()).collect();
            Fault::missing(format!(
                "No running player matches '{wanted}'. Running: {}",
                names.join(", ")
            ))
        })?;
    let name = &player.name;
    if !matches!(player.seek(target), Ok(true)) {
        return Err(Fault::failed(format!("{name} refused to seek.")));
    }
    // It moves when it gets to it, and tells Windows afterwards.
    let mut now = None;
    for _ in 0..10 {
        now = player.state().ok().and_then(|s| s.position);
        if now.is_some_and(|now| (now - target).abs() <= 3.) {
            return Ok(format!("Moved {name} to {}.", clock(Some(target))));
        }
        sleep(Duration::from_millis(200));
    }
    if now.is_none() {
        return Ok(format!(
            "Asked {name} to move to {}. It does not report its position.",
            clock(Some(target))
        ));
    }
    Err(Fault::failed(format!(
        "{name} reports {} after the seek to {}.",
        clock(now),
        clock(Some(target))
    )))
}

fn titled(name: &str, monitor: &str) -> String {
    if monitor.is_empty() {
        name.to_owned()
    } else {
        format!("{name} ({monitor})")
    }
}
fn title(d: &Display) -> String {
    titled(&d.name, &d.monitor)
}
fn connected() -> Result<Vec<Output>> {
    outputs::list().map_err(|e| Fault::failed(format!("Windows did not name the displays: {e}.")))
}
/// One that is off has no number of its own, so it goes by its connection.
fn state(o: &Output) -> String {
    match &o.display {
        Some(display) => format!("{} on", titled(display, &o.monitor)),
        None => format!("{} off", titled(&o.name, &o.monitor)),
    }
}
/// The connected displays that a request means: by number, by connection or by the
/// name of the monitor, if only one has it.
fn meant(all: &[Output], args: &Value, key: &str) -> Result<Vec<Output>> {
    let usage = || {
        Fault::invalid(
            "Give 'enable' and/or 'disable' as lists of display names from list_displays.",
        )
    };
    let names = match &args[key] {
        Value::Null => return Ok(vec![]),
        value => value.as_array().ok_or_else(usage)?,
    };
    let mut found = vec![];
    for name in names {
        let name = name.as_str().ok_or_else(usage)?.trim();
        let same = |text: &str| text.eq_ignore_ascii_case(name);
        let mut these: Vec<&Output> = all
            .iter()
            .filter(|o| same(&o.name) || o.display.as_deref().is_some_and(same))
            .collect();
        if these.is_empty() {
            these = all.iter().filter(|o| same(&o.monitor)).collect();
            these.truncate(if these.len() == 1 { 1 } else { 0 });
        }
        if these.is_empty() {
            let known: Vec<_> = all.iter().map(state).collect();
            return Err(Fault::invalid(format!(
                "Say which display instead of '{name}': {}",
                known.join(", ")
            )));
        }
        found.extend(these.into_iter().cloned());
    }
    Ok(found)
}
fn configure(args: &Value) -> Result<String> {
    let all = connected()?;
    let (on, mut off) = (meant(&all, args, "enable")?, meant(&all, args, "disable")?);
    if on.is_empty() && off.is_empty() {
        return Err(Fault::invalid(
            "Give 'enable' and/or 'disable' as lists of display names from list_displays.",
        ));
    }
    // As on Linux, one that is in both lists stays on.
    off.retain(|o| !on.contains(o));
    if !all
        .iter()
        .any(|o| on.contains(o) || o.display.is_some() && !off.contains(o))
    {
        return Err(Fault::invalid(
            "That would turn every display off; at least one must stay on.",
        ));
    }
    outputs::turn(&on, &off)
        .map_err(|e| Fault::failed(format!("The displays did not change: {e}.")))?;
    let now: Vec<_> = connected()?.iter().map(state).collect();
    Ok(format!("Displays now: {}", now.join(", ")))
}
fn shown(all: &[Display], connected: &[Output]) -> String {
    let off = connected.iter().filter(|o| o.display.is_none());
    let lines: Vec<String> = all
        .iter()
        .map(|d| {
            format!(
                "{}: on, {}x{}, {} Hz, scale {}, {}{}",
                title(d),
                d.mode.width,
                d.mode.height,
                d.mode.refresh,
                d.scale,
                rotation(d.turn),
                if d.primary { ", primary" } else { "" }
            )
        })
        .chain(off.map(|o| format!("{}: off", titled(&o.name, &o.monitor))))
        .collect();
    if lines.is_empty() {
        "No displays are connected.".into()
    } else {
        lines.join("\n")
    }
}
fn rotation(turn: Rotation) -> &'static str {
    let known = ROTATIONS.iter().find(|(_, t)| *t == turn);
    known.map_or("normal", |(name, _)| name)
}
fn display(wanted: &str) -> Result<Display> {
    let all = displays::list();
    let same = |name: &str| name.eq_ignore_ascii_case(wanted);
    let found = if wanted.is_empty() {
        all.first().filter(|_| all.len() == 1)
    } else {
        let named = all.iter().find(|d| same(&d.name));
        named.or_else(|| all.iter().find(|d| same(&d.monitor)))
    };
    found.cloned().ok_or_else(|| {
        let names: Vec<_> = all.iter().map(title).collect();
        Fault::invalid(format!("Say which display: {}", names.join(", ")))
    })
}
fn mode_text(mode: Mode) -> String {
    format!("{}x{}@{}", mode.width, mode.height, mode.refresh)
}
fn summary(d: &Display) -> String {
    format!("{}, {}", mode_text(d.mode), rotation(d.turn))
}
/// The offered mode that a request means: the fastest with this size, which may be
/// given for the display as it lies or upright, and with this refresh rate.
fn pick(offered: &[Mode], size: (u32, u32), refresh: Option<f64>) -> Option<Mode> {
    let fits = |m: &&Mode| {
        ((m.width, m.height) == size || (m.height, m.width) == size)
            && refresh.is_none_or(|r| (f64::from(m.refresh) - r).abs() <= 1.)
    };
    // Two rates may lie equally near, such as 59 and 60 Hz.
    let near = |m: &&Mode| refresh.map_or(0, |r| -((f64::from(m.refresh) - r).abs() * 10.) as i64);
    offered
        .iter()
        .filter(fits)
        .max_by_key(|m| (near(m), m.refresh))
        .copied()
}
fn size(text: &str) -> Option<(u32, u32)> {
    let text = text.to_lowercase().replace(' ', "");
    let (width, height) = text.split_once('x')?;
    Some((width.parse().ok()?, height.parse().ok()?))
}
fn set_mode(args: &Value, record: bool) -> Result<String> {
    let text = |name: &str| args[name].as_str().unwrap_or_default().trim().to_owned();
    let before = display(&text("display"))?;
    let refresh = match &args["refresh_rate"] {
        Value::Null => None,
        value => Some(
            value
                .as_f64()
                .ok_or_else(|| Fault::invalid("'refresh_rate' must be a number of Hz."))?,
        ),
    };
    let wanted =
        match text("resolution") {
            s if s.is_empty() => refresh.map(|_| (before.mode.width, before.mode.height)),
            s => Some(size(&s).ok_or_else(|| {
                Fault::invalid("'resolution' is WIDTHxHEIGHT, such as 2560x1440.")
            })?),
        };
    let turn = match text("rotation") {
        s if s.is_empty() => None,
        s => Some(
            ROTATIONS
                .iter()
                .find(|(name, _)| *name == s)
                .map(|(_, turn)| *turn)
                .ok_or_else(|| {
                    Fault::invalid("Rotation is one of normal, left, inverted, right.")
                })?,
        ),
    };
    if wanted.is_none() && turn.is_none() {
        return Err(Fault::invalid(
            "Say what to change: resolution, refresh_rate or rotation.",
        ));
    }
    let name = title(&before);
    let mode = wanted
        .map(|size| {
            let offered = displays::modes(&before.name);
            pick(&offered, size, refresh).ok_or_else(|| {
                let all: Vec<_> = offered.iter().map(|m| mode_text(*m)).collect();
                let rate = refresh.map(|r| format!("@{r}")).unwrap_or_default();
                Fault::invalid(format!(
                    "{name} has no mode {}x{}{rate}. It offers: {}",
                    size.0,
                    size.1,
                    all.join(", ")
                ))
            })
        })
        .transpose()?;
    displays::change(&before.name, mode, turn)
        .map_err(|e| Fault::failed(format!("{name} did not take this: {e}.")))?;
    let after = display(&before.name)?;
    let sorted = |m: Mode| (m.width.min(m.height), m.width.max(m.height), m.refresh);
    let same = mode.is_none_or(|m| sorted(m) == sorted(after.mode));
    if !same || turn.is_some_and(|t| t != after.turn) {
        return Err(Fault::failed(format!(
            "Windows answered, but display {name} reads {}.",
            summary(&after)
        )));
    }
    let mut note = "";
    if record {
        let size = format!("{}x{}", before.mode.width, before.mode.height);
        let data = json!({"display":before.name,"resolution":size,
            "refresh_rate":before.mode.refresh,"rotation":rotation(before.turn)});
        let text = format!("Changed display {name} from {}", summary(&before));
        if undo::record("display_mode", &text, data).is_err() {
            note = " Undo could not be saved.";
        }
    }
    Ok(format!(
        "Display {name} is now {} (was {}).{note}",
        summary(&after),
        summary(&before)
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_mode_is_picked_by_size_and_rate() {
        let mode = |width, height, refresh| Mode {
            width,
            height,
            refresh,
        };
        let all = [
            mode(1920, 1080, 59),
            mode(1920, 1080, 60),
            mode(1920, 1080, 144),
            mode(1280, 720, 60),
        ];
        assert_eq!(size("1920 X 1080"), Some((1920, 1080)));
        assert!(size("wide").is_none() && size("1920x").is_none());
        assert_eq!(pick(&all, (1920, 1080), None), Some(all[2]));
        assert_eq!(pick(&all, (1920, 1080), Some(60.)), Some(all[1]));
        assert_eq!(pick(&all, (1920, 1080), Some(59.)), Some(all[0]));
        assert_eq!(pick(&all, (1080, 1920), Some(144.)), Some(all[2]));
        assert_eq!(pick(&all, (1920, 1080), Some(75.)), None);
        assert_eq!(pick(&all, (800, 600), None), None);
    }

    #[test]
    fn players_are_described_like_on_linux() {
        let mut state = State {
            status: "Playing",
            title: "Song".into(),
            artist: "Band".into(),
            ..State::default()
        };
        assert_eq!(
            describe("Player", &state),
            "Player: Playing \"Song\" by Band"
        );
        (state.position, state.length) = (Some(62.9), Some(605.));
        state.album = "Album".into();
        assert_eq!(
            describe("Player", &state),
            "Player: Playing \"Song\" by Band from Album at 1:02 of 10:05"
        );
    }
}
