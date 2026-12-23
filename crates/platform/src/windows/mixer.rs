//! The volume of the sound devices and of the programs that play something.
//!
//! A level is the percentage that Windows' own volume slider shows. `level` and
//! `set` concern the device that Windows uses by default; `streams` and
//! `set_streams` the programs, on every device. Windows has no documented way to
//! choose the default device, so there is none here. Without a sound device the
//! answer is `NotFound`. Everything here blocks for a moment.
use super::{
    com::{Apartment, text},
    running,
};
use std::{io, ptr::null};
use windows::{
    Win32::{
        Devices::FunctionDiscovery::PKEY_Device_FriendlyName,
        Foundation::S_OK,
        Media::Audio::{
            AudioSessionStateExpired, DEVICE_STATE_ACTIVE, EDataFlow,
            Endpoints::IAudioEndpointVolume, IAudioSessionControl2, IAudioSessionManager2,
            IMMDevice, IMMDeviceEnumerator, ISimpleAudioVolume, MMDeviceEnumerator, eCapture,
            eConsole, eRender,
        },
        System::Com::{CLSCTX_ALL, CoCreateInstance, STGM_READ},
    },
    core::{BSTR, Interface, Result},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Level {
    pub percent: u8,
    pub muted: bool,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Output,
    Input,
}
impl Side {
    fn flow(self) -> EDataFlow {
        match self {
            Self::Output => eRender,
            Self::Input => eCapture,
        }
    }
}
#[derive(Clone, Debug)]
pub struct Device {
    pub name: String,
    /// Whether Windows uses it unless a program chooses another.
    pub default: bool,
    pub level: Option<Level>,
}
/// Sound that a program plays or has paused.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Stream {
    /// The name that the program gives it, or else the one of its file.
    pub name: String,
    /// The name of its file without the ending, such as `firefox`.
    pub program: String,
    pub pid: u32,
    pub level: Level,
}

/// The current level of the default device.
pub fn level(side: Side) -> io::Result<Level> {
    let _com = Apartment::enter();
    Ok(read(&control(&default(side)?)?)?)
}
/// Change the default device, and tell its level afterwards.
pub fn set(side: Side, percent: Option<u8>, muted: Option<bool>) -> io::Result<Level> {
    let _com = Apartment::enter();
    let control = control(&default(side)?)?;
    // SAFETY: plain calls on an interface that lives here. No program is told who
    // changed the level, which a null pointer stands for.
    unsafe {
        if let Some(percent) = percent {
            control.SetMasterVolumeLevelScalar(share(percent), null())?;
        }
        if let Some(muted) = muted {
            control.SetMute(muted, null())?;
        }
    }
    Ok(read(&control)?)
}
/// The devices that are ready for use, the default one first.
pub fn devices(side: Side) -> io::Result<Vec<Device>> {
    let _com = Apartment::enter();
    let chosen = default(side).ok().and_then(|device| id(&device));
    let mut found: Vec<_> = active(side)?
        .iter()
        .map(|device| Device {
            name: name(device).unwrap_or_else(|_| "unknown".to_owned()),
            default: chosen.is_some() && id(device) == chosen,
            level: control(device).and_then(|c| read(&c)).ok(),
        })
        .collect();
    found.sort_by_key(|device| !device.default);
    Ok(found)
}
/// What programs play on any device.
pub fn streams() -> io::Result<Vec<Stream>> {
    let _com = Apartment::enter();
    Ok(sessions()?.into_iter().map(|(stream, _)| stream).collect())
}
/// Change every stream that `wanted` picks, and tell their levels afterwards.
pub fn set_streams(
    wanted: impl Fn(&Stream) -> bool,
    percent: Option<u8>,
    muted: Option<bool>,
) -> io::Result<Vec<Stream>> {
    let _com = Apartment::enter();
    let mut changed = Vec::new();
    for (mut stream, volume) in sessions()? {
        if !wanted(&stream) {
            continue;
        }
        // SAFETY: as in `set`.
        unsafe {
            if let Some(percent) = percent {
                volume.SetMasterVolume(share(percent), null())?;
            }
            if let Some(muted) = muted {
                volume.SetMute(muted, null())?;
            }
        }
        stream.level = simple(&volume)?;
        changed.push(stream);
    }
    Ok(changed)
}

fn share(percent: u8) -> f32 {
    f32::from(percent.min(100)) / 100.0
}
fn percent(share: f32) -> u8 {
    (share * 100.0).round() as u8
}
fn enumerator() -> Result<IMMDeviceEnumerator> {
    // SAFETY: a plain call. The callers have entered an apartment.
    unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL) }
}
fn default(side: Side) -> io::Result<IMMDevice> {
    // SAFETY: a plain call on an interface that lives here.
    unsafe { enumerator()?.GetDefaultAudioEndpoint(side.flow(), eConsole) }
        .map_err(|_| io::ErrorKind::NotFound.into())
}
fn active(side: Side) -> io::Result<Vec<IMMDevice>> {
    // SAFETY: the places asked for are below the count.
    unsafe {
        let all = enumerator()?.EnumAudioEndpoints(side.flow(), DEVICE_STATE_ACTIVE)?;
        let count = all.GetCount()?;
        Ok((0..count).filter_map(|i| all.Item(i).ok()).collect())
    }
}
fn control(device: &IMMDevice) -> Result<IAudioEndpointVolume> {
    // SAFETY: a plain call that needs no parameters for this interface.
    unsafe { device.Activate(CLSCTX_ALL, None) }
}
fn read(control: &IAudioEndpointVolume) -> Result<Level> {
    // SAFETY: plain calls on an interface that lives.
    unsafe {
        Ok(Level {
            percent: percent(control.GetMasterVolumeLevelScalar()?),
            muted: control.GetMute()?.as_bool(),
        })
    }
}
fn simple(volume: &ISimpleAudioVolume) -> Result<Level> {
    // SAFETY: plain calls on an interface that lives.
    unsafe {
        Ok(Level {
            percent: percent(volume.GetMasterVolume()?),
            muted: volume.GetMute()?.as_bool(),
        })
    }
}
fn id(device: &IMMDevice) -> Option<String> {
    // SAFETY: `text` takes over the string.
    text(unsafe { device.GetId() }.ok()?)
}
/// The name of the device as Settings shows it.
fn name(device: &IMMDevice) -> Result<String> {
    // SAFETY: the store and the value are owned here.
    let value = unsafe {
        device
            .OpenPropertyStore(STGM_READ)?
            .GetValue(&PKEY_Device_FriendlyName)?
    };
    BSTR::try_from(&value).map(|name| String::from_utf16_lossy(&name))
}
fn sessions() -> io::Result<Vec<(Stream, ISimpleAudioVolume)>> {
    let mut found = Vec::new();
    for device in active(Side::Output)? {
        // SAFETY: the places asked for are below the count.
        unsafe {
            let Ok(manager) = device.Activate::<IAudioSessionManager2>(CLSCTX_ALL, None) else {
                continue;
            };
            let Ok(all) = manager.GetSessionEnumerator() else {
                continue;
            };
            for i in 0..all.GetCount()? {
                // A program may end while it is read.
                if let Ok(Some(session)) = all.GetSession(i).and_then(|s| stream(&s.cast()?)) {
                    found.push(session);
                }
            }
        }
    }
    Ok(found)
}
fn stream(session: &IAudioSessionControl2) -> Result<Option<(Stream, ISimpleAudioVolume)>> {
    // SAFETY: plain calls on an interface that lives. `text` takes over the name.
    let (pid, shown, system) = unsafe {
        if session.GetState()? == AudioSessionStateExpired {
            return Ok(None);
        }
        (
            session.GetProcessId()?,
            text(session.GetDisplayName()?).unwrap_or_default(),
            session.IsSystemSoundsSession() == S_OK,
        )
    };
    let program = running::file(pid)
        .and_then(|file| Some(file.file_stem()?.to_string_lossy().into_owned()))
        .unwrap_or_default();
    let name = if system {
        "System sounds".to_owned()
    } else if shown.is_empty() || shown.starts_with('@') {
        program.clone()
    } else {
        shown
    };
    let volume: ISimpleAudioVolume = session.cast()?;
    let stream = Stream {
        name,
        program,
        pid,
        level: simple(&volume)?,
    };
    Ok(Some((stream, volume)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::windows::sound;
    use std::{process::id, thread, time::Duration};

    /// Whether there is a device to test with. The test machine must have one.
    fn device(side: Side) -> bool {
        match level(side) {
            Ok(_) => true,
            Err(e) => {
                assert_eq!(e.kind(), io::ErrorKind::NotFound);
                assert!(devices(side).unwrap().iter().all(|d| !d.default));
                assert!(set(side, Some(1), None).is_err());
                let required = std::env::var_os("HAPPY_BOT_SOUND_REQUIRED").is_some();
                assert!(!required, "there is no sound device");
                println!("NOT CHECKED: this computer has no sound device ({side:?}).");
                false
            }
        }
    }

    #[test]
    fn the_volume_is_changed_and_put_back() {
        for side in [Side::Output, Side::Input] {
            if !device(side) {
                continue;
            }
            let before = level(side).unwrap();
            let changed = set(side, Some(37), Some(!before.muted));
            let read = level(side);
            let after = set(side, Some(before.percent), Some(before.muted));
            assert_eq!((changed.unwrap(), after.unwrap()), (read.unwrap(), before));
            let all = devices(side).unwrap();
            println!("{all:?}");
            assert!(all[0].default && all[0].level == Some(before));
            assert!(all.iter().filter(|d| d.default).count() == 1);
            assert!(all.iter().all(|d| !d.name.is_empty()));
        }
    }

    #[test]
    fn one_program_becomes_quieter() {
        if !device(Side::Output) {
            return;
        }
        // Three seconds of silence, 8000 samples of one byte per second.
        let samples = 3 * 8000u32;
        let mut wave = b"RIFF".to_vec();
        wave.extend((36 + samples).to_le_bytes());
        wave.extend(b"WAVEfmt \x10\0\0\0\x01\0\x01\0\x40\x1f\0\0\x40\x1f\0\0\x01\0\x08\0data");
        wave.extend(samples.to_le_bytes());
        wave.resize(wave.len() + samples as usize, 0x80);
        let playing = thread::spawn(move || sound::play(&wave));
        let mine = |s: &Stream| s.pid == id();
        thread::sleep(Duration::from_millis(1000));
        let everyone = level(Side::Output).unwrap();
        let all = streams().unwrap();
        println!("{all:?}");
        assert!(all.iter().any(mine));
        let changed = set_streams(mine, Some(40), Some(true)).unwrap();
        assert!(!changed.is_empty());
        let wanted = Level {
            percent: 40,
            muted: true,
        };
        assert!(changed.iter().all(|s| mine(s) && s.level == wanted));
        assert_eq!(level(Side::Output).unwrap(), everyone);
        // Windows remembers it for the next start of this program.
        set_streams(mine, Some(100), Some(false)).unwrap();
        assert!(playing.join().unwrap());
    }
}
