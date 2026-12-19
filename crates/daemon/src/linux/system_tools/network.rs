//! Wi-Fi networks and VPN profiles through NetworkManager's `nmcli`,
//! ported from Happy Bot KDE `tools/system.py` and `tools/devices.py`.
//!
//! Listing is read-only. `connect_wifi` and `set_vpn` run `nmcli` with
//! the reference's deadlines (60 seconds) and then read the active
//! connections back, so a profile that did not come up (or down) is
//! reported as a failure even when `nmcli` exits successfully. Radio power
//! stays in `controls` as `set_radio`. The Wi-Fi password is passed as an
//! argument exactly as the reference does; it never appears in results.
use super::{Fault, Result, Value, checked, text};
use happy_bot_platform::devices;

pub(super) const NAMES: &[&str] = &[
    "list_wifi_networks",
    "connect_wifi",
    "vpn_connections",
    "set_vpn",
];

async fn wifi_on() -> Result<bool> {
    Ok(checked("nmcli", &["-t", "-f", "WIFI", "radio"], 20).await? == "enabled")
}
async fn networks() -> Result<String> {
    if !wifi_on().await? {
        return Ok("Wi-Fi is turned off. Use set_radio to turn it on.".into());
    }
    let rows = checked(
        "nmcli",
        &[
            "-t",
            "-f",
            "IN-USE,SSID,SIGNAL,SECURITY",
            "device",
            "wifi",
            "list",
        ],
        30,
    )
    .await?;
    let lines: Vec<String> = devices::wifi_networks(&rows)
        .into_iter()
        .map(|w| {
            format!(
                "{}{}  signal {}%  {}",
                if w.in_use { "* " } else { "  " },
                w.ssid,
                w.signal,
                if w.security.is_empty() {
                    "open"
                } else {
                    &w.security
                }
            )
        })
        .collect();
    Ok(if lines.is_empty() {
        "No Wi-Fi networks are in range.".into()
    } else {
        lines.join("\n")
    })
}
async fn active_wifi() -> Result<Vec<String>> {
    Ok(devices::active_wifi(
        &checked(
            "nmcli",
            &["-t", "-f", "NAME,TYPE", "connection", "show", "--active"],
            20,
        )
        .await?,
    ))
}
async fn connect(args: &Value) -> Result<String> {
    let ssid = text(args, "ssid")?;
    let mut command = vec!["device", "wifi", "connect", ssid];
    let password = args["password"].as_str().unwrap_or_default();
    if !password.is_empty() {
        command.extend(["password", password]);
    }
    let said = checked("nmcli", &command, 60).await?;
    // NetworkManager names a new profile after the SSID. An older profile can
    // carry another name, so also accept the in-use network from the scan.
    let active = active_wifi().await?;
    let in_use = devices::wifi_networks(
        &checked(
            "nmcli",
            &[
                "-t",
                "-f",
                "IN-USE,SSID,SIGNAL,SECURITY",
                "device",
                "wifi",
                "list",
                "--rescan",
                "no",
            ],
            30,
        )
        .await
        .unwrap_or_default(),
    )
    .into_iter()
    .any(|w| w.in_use && w.ssid == ssid);
    if !active.iter().any(|n| n == ssid) && !in_use {
        return Err(Fault::failed(format!(
            "NetworkManager accepted the request, but {ssid} is not the active Wi-Fi network."
        )));
    }
    Ok(if said.is_empty() {
        format!("Connected to {ssid}.")
    } else {
        said
    })
}
async fn vpns() -> Result<Vec<devices::Vpn>> {
    Ok(devices::vpns(
        &checked(
            "nmcli",
            &["-t", "-f", "NAME,TYPE,ACTIVE", "connection", "show"],
            20,
        )
        .await?,
    ))
}
fn listing(found: &[devices::Vpn]) -> String {
    if found.is_empty() {
        return "No VPN connections are set up. They are added in System Settings, Wi-Fi & Networking."
            .into();
    }
    found
        .iter()
        .map(|v| {
            format!(
                "{} ({}){}",
                v.name,
                v.kind,
                if v.active { " connected" } else { "" }
            )
        })
        .collect::<Vec<_>>()
        .join("\n")
}
async fn set_vpn(args: &Value) -> Result<String> {
    let name = args["name"]
        .as_str()
        .unwrap_or_default()
        .trim()
        .to_lowercase();
    let connect = args["connect"]
        .as_bool()
        .ok_or_else(|| Fault::invalid("'connect' must be true or false."))?;
    let all = vpns().await?;
    let matches: Vec<&devices::Vpn> = all
        .iter()
        .filter(|v| name.is_empty() || v.name.to_lowercase().contains(&name))
        .collect();
    if matches.len() != 1 {
        return Err(Fault::invalid(format!("Say which VPN. {}", listing(&all))));
    }
    let profile = matches[0].name.clone();
    checked(
        "nmcli",
        &[
            "connection",
            if connect { "up" } else { "down" },
            "id",
            &profile,
        ],
        60,
    )
    .await?;
    let now = vpns().await?;
    if now.iter().find(|v| v.name == profile).map(|v| v.active) != Some(connect) {
        return Err(Fault::failed(format!(
            "NetworkManager accepted the request, but {profile} is {} connected.",
            if connect { "not" } else { "still" }
        )));
    }
    Ok(format!(
        "{} {profile}.",
        if connect {
            "Connected to"
        } else {
            "Disconnected from"
        }
    ))
}

pub(super) async fn run(name: &str, args: &Value) -> Result<String> {
    match name {
        "list_wifi_networks" => networks().await,
        "connect_wifi" => connect(args).await,
        "vpn_connections" => Ok(listing(&vpns().await?)),
        _ => set_vpn(args).await,
    }
}
