//! Shared session connection. Keeping the connection alive matters for
//! inhibitors, exported services, portal handles and their ownership.
use super::api::{Fault, Result};
use std::time::Duration;
use tokio::sync::OnceCell;
use zbus::{Connection, Proxy};

static SESSION: OnceCell<Connection> = OnceCell::const_new();

pub(super) fn unavailable(_: zbus::Error) -> Fault {
    Fault::new(
        "unavailable",
        "The desktop service did not accept this request.",
    )
}
pub(super) async fn session() -> Result<Connection> {
    let bus = SESSION
        .get_or_try_init(|| async {
            zbus::connection::Builder::session()?
                .method_timeout(Duration::from_secs(5))
                .build()
                .await
        })
        .await
        .map_err(unavailable)?;
    Ok(bus.clone())
}
pub(super) async fn proxy(service: &str, path: &str, interface: &str) -> Result<Proxy<'static>> {
    Proxy::new_owned(
        session().await?,
        service.to_owned(),
        path.to_owned(),
        interface.to_owned(),
    )
    .await
    .map_err(unavailable)
}
/// A home page refresh must not activate a missing desktop component.
pub(super) async fn running(service: &str, path: &str, interface: &str) -> Result<Proxy<'static>> {
    let bus = proxy(
        "org.freedesktop.DBus",
        "/org/freedesktop/DBus",
        "org.freedesktop.DBus",
    )
    .await?;
    let owned: bool = bus
        .call("NameHasOwner", &(service,))
        .await
        .map_err(unavailable)?;
    if !owned {
        return Err(Fault::new(
            "unavailable",
            "The desktop service is not running.",
        ));
    }
    proxy(service, path, interface).await
}
pub(super) fn desktop(name: &str) -> bool {
    std::env::var("XDG_CURRENT_DESKTOP")
        .unwrap_or_default()
        .split(':')
        .any(|v| v.eq_ignore_ascii_case(name))
}
