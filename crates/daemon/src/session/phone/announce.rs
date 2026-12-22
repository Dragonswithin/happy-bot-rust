//! The announcement on the home network, `_happybot._tcp` through Avahi.
//!
//! It says that a Happy Bot is here, on which port, and the first bytes of the
//! computer's key pin so that a paired phone recognizes its own computer. It carries
//! no user or computer name of ours. Avahi drops the entry when the connection that
//! made it closes, so `Announcement` only has to be kept and dropped. Without Avahi
//! nothing is announced and phones use the addresses from their pairing.
use super::store::Pin;
use std::time::Duration;
use zbus::{Connection, Proxy, zvariant::OwnedObjectPath};

const SERVICE: &str = "org.freedesktop.Avahi";

pub(super) struct Announcement {
    _bus: Connection,
}
pub(super) async fn start(pin: &Pin, port: u16) -> zbus::Result<Announcement> {
    // Its own connection: closing it is how the entry is withdrawn.
    let bus = zbus::connection::Builder::system()?
        .method_timeout(Duration::from_secs(5))
        .build()
        .await?;
    let server = Proxy::new(&bus, SERVICE, "/", "org.freedesktop.Avahi.Server").await?;
    let path: OwnedObjectPath = server.call("EntryGroupNew", &()).await?;
    let group = Proxy::new(&bus, SERVICE, path, "org.freedesktop.Avahi.EntryGroup").await?;
    let id = pin.short();
    let text = [format!("v={}", super::LINK_VERSION), format!("id={id}")].map(String::into_bytes);
    // Any interface and any protocol, in the default domain, for this host.
    let _: () = group
        .call(
            "AddService",
            &(
                -1i32,
                -1i32,
                0u32,
                format!("Happy Bot {}", &id[..4]),
                "_happybot._tcp",
                "",
                "",
                port,
                text.as_slice(),
            ),
        )
        .await?;
    let _: () = group.call("Commit", &()).await?;
    Ok(Announcement { _bus: bus })
}
