//! Bluetooth accessories through BlueZ's `bluetoothctl`, ported from Happy
//! Bot KDE `tools/devices.py`.
//!
//! `bluetooth_devices` lists every known device with its pairing,
//! connection and reported battery. `bluetooth_action` resolves one device
//! by part of its name (pairing first scans for ten seconds), runs the
//! action, and then reads `bluetoothctl devices Connected` back: a connect
//! must show the device connected and a disconnect must not. The reference
//! also requires "successful" in a connect's output. Adapter power stays in
//! `controls` as `set_radio`.
use super::{Fault, Result, Value, checked};
use happy_bot_platform::devices;

pub(super) const NAMES: &[&str] = &["bluetooth_devices", "bluetooth_action"];

/// `(address, name, connected)` for every device BlueZ knows.
async fn known() -> Result<Vec<(String, String, bool)>> {
    let all = devices::bluetooth_devices(&checked("bluetoothctl", &["devices"], 20).await?);
    let connected = connected().await?;
    Ok(all
        .into_iter()
        .map(|(a, n)| {
            let on = connected.contains(&a);
            (a, n, on)
        })
        .collect())
}
async fn connected() -> Result<Vec<String>> {
    Ok(
        devices::bluetooth_devices(&checked("bluetoothctl", &["devices", "Connected"], 20).await?)
            .into_iter()
            .map(|(a, _)| a)
            .collect(),
    )
}
async fn list() -> Result<String> {
    let mut rows = vec![];
    for (address, name, on) in known().await? {
        let mut details = vec![if on { "connected" } else { "disconnected" }.to_owned()];
        let info = checked("bluetoothctl", &["info", &address], 3)
            .await
            .unwrap_or_default();
        let (paired, battery) = devices::bluetooth_info(&info);
        if let Some(p) = paired {
            details.insert(0, if p { "paired" } else { "unpaired" }.into())
        }
        if let Some(b) = battery {
            details.push(format!("battery {b}%"))
        }
        rows.push(format!("{name}: {}", details.join(", ")))
    }
    Ok(if rows.is_empty() {
        "No Bluetooth devices are known. Put the device in pairing mode and ask to pair it.".into()
    } else {
        rows.join("\n")
    })
}
async fn action(args: &Value) -> Result<String> {
    let action = args["action"].as_str().unwrap_or_default();
    if !matches!(action, "connect" | "disconnect" | "pair") {
        return Err(Fault::invalid(
            "'action' must be connect, disconnect or pair.",
        ));
    }
    let wanted = args["device"]
        .as_str()
        .unwrap_or_default()
        .trim()
        .to_lowercase();
    if action == "pair" {
        checked("bluetoothctl", &["--timeout", "10", "scan", "on"], 20).await?;
    }
    let matches: Vec<_> = known()
        .await?
        .into_iter()
        .filter(|(_, n, _)| !wanted.is_empty() && n.to_lowercase().contains(&wanted))
        .collect();
    if matches.len() != 1 {
        return Err(Fault::invalid(format!(
            "Say which device ({} match '{wanted}'). Known: {}",
            matches.len(),
            list().await?
        )));
    }
    let (address, name, _) = &matches[0];
    if action == "pair" {
        checked("bluetoothctl", &["pair", address], 60).await?;
        checked("bluetoothctl", &["trust", address], 20).await?;
    }
    let disconnect = action == "disconnect";
    let output = checked(
        "bluetoothctl",
        &[if disconnect { "disconnect" } else { "connect" }, address],
        40,
    )
    .await?;
    if !disconnect && !output.to_lowercase().contains("successful") {
        let tail: String = output
            .trim()
            .chars()
            .rev()
            .take(300)
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
            .collect();
        return Err(Fault::failed(format!(
            "{name} did not connect: {tail}. Is it switched on and nearby?"
        )));
    }
    if connected().await?.contains(address) == disconnect {
        return Err(Fault::failed(format!(
            "bluetoothctl answered, but {name} is {}.",
            if disconnect {
                "still connected"
            } else {
                "not connected"
            }
        )));
    }
    Ok(format!(
        "{} {name}.",
        if disconnect {
            "Disconnected"
        } else {
            "Connected"
        }
    ))
}

pub(super) async fn run(name: &str, args: &Value) -> Result<String> {
    match name {
        "bluetooth_devices" => list().await,
        _ => action(args).await,
    }
}
