//! The programs that play music or films, as Windows' own media keys see them.
//!
//! A player announces itself to Windows with its title and position, and Windows
//! hands on what a person presses. `players` returns the one that the media keys
//! would reach first. `Player` keeps hold of it, so a press reaches the same one
//! again. A program that does not announce itself is not found here. Everything
//! here waits for Windows, briefly.
use super::com;
use std::{
    io,
    time::{Duration, SystemTime},
};
use windows::{
    Media::Control::{
        GlobalSystemMediaTransportControlsSession as Session,
        GlobalSystemMediaTransportControlsSessionManager as Manager,
        GlobalSystemMediaTransportControlsSessionPlaybackStatus as Status,
    },
    Win32::UI::Shell::{IShellItem, SHCreateItemFromParsingName, SIGDN_NORMALDISPLAY},
    core::{HSTRING, Result},
};

/// Windows counts time in units of 100 nanoseconds.
const SECOND: f64 = 1e7;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Press {
    PlayPause,
    Play,
    Pause,
    Stop,
    Next,
    Previous,
}
#[derive(Debug)]
pub struct Player {
    /// The name of the program in the Start menu, or what it calls itself.
    pub name: String,
    session: Session,
}
/// What a player tells about itself now. Times are in seconds.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct State {
    pub status: &'static str,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub position: Option<f64>,
    pub length: Option<f64>,
}

pub fn players() -> io::Result<Vec<Player>> {
    let manager = Manager::RequestAsync()?.join()?;
    let mut found: Vec<Player> = Vec::new();
    let mut all: Vec<Session> = manager.GetSessions()?.into_iter().collect();
    // There is no current one when nothing plays, which Windows calls an error.
    if let Ok(current) = manager.GetCurrentSession()
        && let Some(place) = all.iter().position(|s| *s == current)
    {
        let first = all.remove(place);
        all.insert(0, first);
    }
    for session in all {
        // It may have ended in the meantime.
        if let Ok(id) = session.SourceAppUserModelId() {
            found.push(Player {
                name: name(&id.to_string_lossy()),
                session,
            });
        }
    }
    Ok(found)
}
impl Player {
    pub fn state(&self) -> io::Result<State> {
        let info = self.session.GetPlaybackInfo()?;
        let status = info.PlaybackStatus()?;
        let said = self.session.TryGetMediaPropertiesAsync()?.join()?;
        let text = |value: Result<HSTRING>| value.unwrap_or_default().to_string_lossy();
        let mut state = State {
            status: match status {
                Status::Playing => "Playing",
                Status::Paused => "Paused",
                Status::Stopped => "Stopped",
                Status::Changing => "Changing",
                _ => "Open",
            },
            title: text(said.Title()),
            artist: text(said.Artist()),
            album: text(said.AlbumTitle()),
            ..State::default()
        };
        let line = self.session.GetTimelineProperties()?;
        let start = line.StartTime()?.duration;
        let length = (line.EndTime()?.duration - start) as f64 / SECOND;
        // Without a length the player has not told anything about the time.
        if length > 0.0 {
            // The position is the one at the time of the last report.
            let mut position = (line.Position()?.duration - start) as f64 / SECOND;
            if status == Status::Playing {
                let rate = info.PlaybackRate().and_then(|r| r.Value()).unwrap_or(1.0);
                position += rate * since(line.LastUpdatedTime()?.universal_time);
            }
            state.position = Some(position.clamp(0.0, length));
            state.length = Some(length);
        }
        Ok(state)
    }
    /// Hand on a press. `false` when the player does not take it.
    pub fn press(&self, press: Press) -> io::Result<bool> {
        let session = &self.session;
        Ok(match press {
            Press::PlayPause => session.TryTogglePlayPauseAsync(),
            Press::Play => session.TryPlayAsync(),
            Press::Pause => session.TryPauseAsync(),
            Press::Stop => session.TryStopAsync(),
            Press::Next => session.TrySkipNextAsync(),
            Press::Previous => session.TrySkipPreviousAsync(),
        }?
        .join()?)
    }
    /// Ask it to go on from this many seconds after the start.
    pub fn seek(&self, seconds: f64) -> io::Result<bool> {
        let start = self.session.GetTimelineProperties()?.StartTime()?.duration;
        let wanted = start + (seconds * SECOND) as i64;
        Ok(self
            .session
            .TryChangePlaybackPositionAsync(wanted)?
            .join()?)
    }
}
/// The seconds since a time of Windows, which counts from the year 1601.
fn since(time: i64) -> f64 {
    const UNTIL_1970: Duration = Duration::from_secs(11_644_473_600);
    let now = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .unwrap_or_default()
        + UNTIL_1970;
    // A player that never reported a time says zero.
    if time <= 0 {
        return 0.0;
    }
    (now.as_secs_f64() - time as f64 / SECOND).max(0.0)
}
/// A name for people. The ID may be a program's file, or a code that only the
/// Start menu can explain.
fn name(id: &str) -> String {
    if let Some(program) = id.strip_suffix(".exe").or_else(|| id.strip_suffix(".EXE")) {
        return program.rsplit('\\').next().unwrap_or(program).to_owned();
    }
    let _com = com::Apartment::enter();
    // SAFETY: the text outlives the call, and `text` takes over the name.
    let known = unsafe {
        let place = HSTRING::from(format!(r"shell:AppsFolder\{id}"));
        SHCreateItemFromParsingName::<_, _, IShellItem>(&place, None)
            .and_then(|item| item.GetDisplayName(SIGDN_NORMALDISPLAY))
            .ok()
            .and_then(com::text)
    };
    known.unwrap_or_else(|| id.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::windows::stage::{DESK, Stage};
    use std::{
        sync::{Arc, Mutex},
        thread::sleep,
        time::Instant,
    };
    use windows::{
        Foundation::{TimeSpan, TypedEventHandler},
        Media::{
            MediaPlaybackStatus, MediaPlaybackType, SystemMediaTransportControls,
            SystemMediaTransportControlsButton,
            SystemMediaTransportControlsTimelineProperties as Line,
        },
        Win32::System::WinRT::ISystemMediaTransportControlsInterop,
        core::factory,
    };

    const TITLE: &str = "A song for the test of Happy Bot";

    #[test]
    fn a_player_is_seen_and_takes_presses() {
        let _desk = DESK.lock().unwrap_or_else(|e| e.into_inner());
        let stage = Stage::open("Happy Bot test player");
        // SAFETY: the window lives until the end of the test.
        let controls: SystemMediaTransportControls = unsafe {
            factory::<SystemMediaTransportControls, ISystemMediaTransportControlsInterop>()
                .and_then(|make| make.GetForWindow(stage.window()))
                .unwrap()
        };
        let pressed = Arc::new(Mutex::new(Vec::new()));
        let line = |position: f64| {
            let line = Line::new().unwrap();
            let time = |seconds: f64| TimeSpan {
                duration: (seconds * SECOND) as i64,
            };
            line.SetStartTime(time(0.0)).unwrap();
            line.SetMinSeekTime(time(0.0)).unwrap();
            line.SetPosition(time(position)).unwrap();
            line.SetMaxSeekTime(time(200.0)).unwrap();
            line.SetEndTime(time(200.0)).unwrap();
            line
        };
        controls.SetIsEnabled(true).unwrap();
        controls.SetIsPlayEnabled(true).unwrap();
        controls.SetIsPauseEnabled(true).unwrap();
        controls
            .ButtonPressed(&TypedEventHandler::new({
                let pressed = pressed.clone();
                move |_,
                      event: windows::core::Ref<
                    windows::Media::SystemMediaTransportControlsButtonPressedEventArgs,
                >| {
                    pressed.lock().unwrap().push(event.ok()?.Button()?);
                    Ok(())
                }
            }))
            .unwrap();
        controls
            .PlaybackPositionChangeRequested(&TypedEventHandler::new({
                move |from: windows::core::Ref<SystemMediaTransportControls>,
                      event: windows::core::Ref<
                    windows::Media::PlaybackPositionChangeRequestedEventArgs,
                >| {
                    let line = Line::new()?;
                    line.SetEndTime(TimeSpan {
                        duration: (200.0 * SECOND) as i64,
                    })?;
                    line.SetMaxSeekTime(TimeSpan {
                        duration: (200.0 * SECOND) as i64,
                    })?;
                    line.SetPosition(event.ok()?.RequestedPlaybackPosition()?)?;
                    from.ok()?.UpdateTimelineProperties(&line)
                }
            }))
            .unwrap();
        let shown = controls.DisplayUpdater().unwrap();
        shown.SetType(MediaPlaybackType::Music).unwrap();
        let music = shown.MusicProperties().unwrap();
        music.SetTitle(&HSTRING::from(TITLE)).unwrap();
        music.SetArtist(&HSTRING::from("Nobody")).unwrap();
        shown.Update().unwrap();
        controls.UpdateTimelineProperties(&line(20.0)).unwrap();
        controls
            .SetPlaybackStatus(MediaPlaybackStatus::Paused)
            .unwrap();

        let until = Instant::now() + Duration::from_secs(10);
        let (player, state) = loop {
            let all = players().unwrap();
            let states: Vec<_> = all.iter().map(|p| p.state()).collect();
            let place = states
                .iter()
                .position(|s| s.as_ref().is_ok_and(|s| s.title == TITLE));
            if let Some(place) = place {
                let state = states.into_iter().nth(place).unwrap().unwrap();
                break (all.into_iter().nth(place).unwrap(), state);
            }
            assert!(Instant::now() < until, "not among {all:?} {states:?}");
            sleep(Duration::from_millis(100));
        };
        println!("{} {state:?}", player.name);
        assert_eq!((state.status, state.artist.as_str()), ("Paused", "Nobody"));
        assert_eq!((state.position, state.length), (Some(20.0), Some(200.0)));
        assert!(!player.name.is_empty());
        let wait = |ready: &dyn Fn() -> bool| {
            let until = Instant::now() + Duration::from_secs(5);
            while !ready() && Instant::now() < until {
                sleep(Duration::from_millis(50));
            }
            ready()
        };
        assert!(player.press(Press::Play).unwrap());
        let play = || {
            let pressed = pressed.lock().unwrap();
            pressed.as_slice() == [SystemMediaTransportControlsButton::Play]
        };
        assert!(wait(&play), "{:?}", pressed.lock().unwrap());
        assert!(player.seek(75.0).unwrap());
        let there = || player.state().unwrap().position == Some(75.0);
        assert!(wait(&there), "{:?}", player.state());
        // The running time counts from the last report.
        controls
            .SetPlaybackStatus(MediaPlaybackStatus::Playing)
            .unwrap();
        let on = || {
            let state = player.state().unwrap();
            state.status == "Playing" && state.position.is_some_and(|p| p > 75.2 && p < 90.0)
        };
        assert!(wait(&on), "{:?}", player.state());
    }

    #[test]
    fn the_name_of_a_file_is_a_name() {
        assert_eq!(name("Spotify.exe"), "Spotify");
        assert_eq!(name(r"C:\Program Files\Player\play it.EXE"), "play it");
        assert_eq!(name("Nothing.With.This.Name"), "Nothing.With.This.Name");
    }
}
