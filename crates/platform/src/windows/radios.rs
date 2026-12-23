//! The switches for Wi-Fi and Bluetooth, the same ones as in Windows' quick settings.
//!
//! A computer may have several radios of a kind. They count as on when one of them
//! is on, and `switch` changes them all and waits until they say so. Windows lets a
//! person forbid programs to do this (Settings, Privacy, Radios), and a switch on
//! the case may keep a radio off. Everything here waits for Windows, briefly.
use std::{io, thread::sleep, time::Duration};
use windows::{
    Devices::Radios::{Radio, RadioAccessStatus, RadioKind, RadioState},
    Networking::Connectivity::{NetworkConnectivityLevel, NetworkInformation},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Wifi,
    Bluetooth,
}

fn all(kind: Kind) -> io::Result<Vec<Radio>> {
    let wanted = match kind {
        Kind::Wifi => RadioKind::WiFi,
        Kind::Bluetooth => RadioKind::Bluetooth,
    };
    Ok(Radio::GetRadiosAsync()?
        .join()?
        .into_iter()
        .filter(|radio| radio.Kind().is_ok_and(|kind| kind == wanted))
        .collect())
}
fn lit(radio: &Radio) -> bool {
    radio.State().is_ok_and(|state| state == RadioState::On)
}
/// Whether the radio is on, or `None` when this computer has none.
pub fn on(kind: Kind) -> io::Result<Option<bool>> {
    let all = all(kind)?;
    Ok((!all.is_empty()).then(|| all.iter().any(lit)))
}
/// Switch every radio of this kind. `NotFound` when there is none.
pub fn switch(kind: Kind, on: bool) -> io::Result<()> {
    let all = all(kind)?;
    if all.is_empty() {
        return Err(io::ErrorKind::NotFound.into());
    }
    allowed(Radio::RequestAccessAsync()?.join()?)?;
    let wanted = if on { RadioState::On } else { RadioState::Off };
    for radio in &all {
        allowed(radio.SetStateAsync(wanted)?.join()?)?;
    }
    // Windows may accept the change before the device has made it.
    for _ in 0..30 {
        if all.iter().all(|radio| lit(radio) == on) {
            return Ok(());
        }
        sleep(Duration::from_millis(100));
    }
    Err(io::Error::other("it did not change"))
}
fn allowed(answer: RadioAccessStatus) -> io::Result<()> {
    match answer {
        RadioAccessStatus::Allowed => Ok(()),
        RadioAccessStatus::DeniedByUser => Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "programs may not switch radios (Settings, Privacy & security, Radios)",
        )),
        _ => Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "the system does not allow it",
        )),
    }
}
/// The name of the connected Wi-Fi network, or `None`.
pub fn network() -> io::Result<Option<String>> {
    Ok(NetworkInformation::GetConnectionProfiles()?
        .into_iter()
        .find(|profile| {
            profile.IsWlanConnectionProfile().unwrap_or(false)
                && profile
                    .GetNetworkConnectivityLevel()
                    .is_ok_and(|level| level != NetworkConnectivityLevel::None)
        })
        .and_then(|profile| profile.ProfileName().ok())
        .map(|name| name.to_string_lossy()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_radio_is_switched_and_put_back() {
        println!("network: {:?}", network().unwrap());
        for kind in [Kind::Wifi, Kind::Bluetooth] {
            let Some(before) = on(kind).unwrap() else {
                let no = switch(kind, true).unwrap_err();
                assert_eq!(no.kind(), io::ErrorKind::NotFound);
                println!("NOT CHECKED: this computer has no {kind:?} radio.");
                continue;
            };
            // The tests must keep the network that they run over.
            if kind == Kind::Wifi && network().unwrap().is_some() {
                println!("NOT CHECKED: Wi-Fi is in use.");
                continue;
            }
            let there = switch(kind, !before).map(|()| on(kind).unwrap());
            switch(kind, before).unwrap();
            assert_eq!(there.unwrap(), Some(!before));
            assert_eq!(on(kind).unwrap(), Some(before));
        }
    }
}
