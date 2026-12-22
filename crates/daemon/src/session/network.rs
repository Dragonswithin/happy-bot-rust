//! Requests are made to a single configured origin. Redirects, forwarded
//! credentials, proxy environment variables and userinfo are never accepted.
use super::api::{Fault, Result};
use happy_bot_core::loopback;
use reqwest::{
    Client,
    header::{HeaderMap, HeaderName, HeaderValue},
};
use serde_json::Value;
use std::{collections::BTreeMap, net::SocketAddr, time::Duration};
use url::Url;
pub(super) fn endpoint(address: &str) -> Result<Url> {
    let invalid =
        || Fault::invalid("Choose an HTTP or HTTPS service address without embedded credentials.");
    let url = Url::parse(address).map_err(|_| invalid())?;
    if !matches!(url.scheme(), "http" | "https")
        || !url.has_host()
        || !url.username().is_empty()
        || url.password().is_some()
        || url.fragment().is_some()
        || url.port() == Some(0)
        || address.contains('\\')
        || address.chars().any(char::is_control)
    {
        return Err(invalid());
    }
    Ok(url)
}
/// Ask a service on this computer, such as a chat engine, for JSON.
pub(super) async fn local(addr: &str, path: &str, data: Option<Value>) -> Result {
    if !loopback(addr) {
        return Err(Fault::denied("Choose a service on this computer."));
    }
    let url = endpoint(&format!("{addr}{path}"))?;
    let http = client(&url, Duration::from_secs(8))?;
    let reply = match data {
        Some(body) => http.post(url).json(&body),
        None => http.get(url),
    }
    .send()
    .await
    .map_err(unreachable)?;
    serde_json::from_slice(&read(reply, 8 * 1024 * 1024).await?)
        .map_err(|_| Fault::failed("The local chat engine sent an invalid response."))
}
pub(super) fn client(url: &Url, deadline: Duration) -> Result<Client> {
    client_with_roots(url, deadline, None)
}
pub(super) fn client_with_roots(
    url: &Url,
    deadline: Duration,
    certs: Option<Vec<reqwest::Certificate>>,
) -> Result<Client> {
    let mut builder = Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(deadline)
        .connect_timeout(Duration::from_secs(12))
        .read_timeout(deadline.min(Duration::from_secs(180)));
    if let Some(roots) = certs {
        builder = builder.tls_certs_only(roots);
    }
    if url.host_str() == Some("localhost") {
        let port = url.port_or_known_default().unwrap_or(80);
        builder = builder.resolve_to_addrs(
            "localhost",
            &[
                SocketAddr::from(([127, 0, 0, 1], port)),
                SocketAddr::from(([0, 0, 0, 0, 0, 0, 0, 1], port)),
            ],
        );
    }
    builder
        .build()
        .map_err(|_| Fault::failed("Could not start the network client."))
}
pub(super) fn headers(map: &BTreeMap<String, String>) -> Result<HeaderMap> {
    let bad = || Fault::invalid("Check your service request headers.");
    let mut headers = HeaderMap::new();
    for (k, v) in map {
        let key = HeaderName::from_bytes(k.as_bytes()).map_err(|_| bad())?;
        if matches!(
            key.as_str(),
            "host"
                | "connection"
                | "content-length"
                | "content-type"
                | "transfer-encoding"
                | "accept-encoding"
                | "proxy-authorization"
                | "upgrade"
                | "expect"
                | "te"
                | "trailer"
                | "proxy-connection"
        ) {
            return Err(bad());
        }
        let mut value = HeaderValue::from_str(v).map_err(|_| bad())?;
        value.set_sensitive(true);
        headers.insert(key, value);
    }
    Ok(headers)
}
pub(super) fn unreachable(err: reqwest::Error) -> Fault {
    if err.is_timeout() {
        Fault::new("timeout", "The service did not respond in time.")
    } else {
        Fault::new(
            "unavailable",
            "Could not reach the configured service. Check the address and that the service is running.",
        )
    }
}
pub(super) fn status(code: reqwest::StatusCode) -> Fault {
    let message = match code.as_u16() {
        401 | 403 => "Access was refused. Check the key and access permissions.",
        404 => "The service or model was not found. Check the address and model ID.",
        413 => "The request was too long. Try a shorter message or a new chat.",
        429 => "The service is busy or its quota has been reached.",
        300..=399 => "The service tried to redirect the request. Set its final address instead.",
        500..600 => "The service could not process the request. Try again or choose another model.",
        _ => "The service rejected the request. Check its settings and compatibility.",
    };
    Fault::new("provider", format!("{message} (HTTP {})", code.as_u16()))
}
pub(super) async fn read(mut response: reqwest::Response, limit: usize) -> Result<Vec<u8>> {
    if !response.status().is_success() {
        return Err(status(response.status()));
    }
    let mut out = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(unreachable)? {
        if chunk.len() > limit - out.len() {
            return Err(Fault::failed("The service returned too much data."));
        }
        out.extend_from_slice(&chunk);
    }
    Ok(out)
}
fn private_ip(ip: std::net::IpAddr) -> bool {
    match ip {
        std::net::IpAddr::V4(a) => {
            a.is_private()
                || a.is_loopback()
                || a.is_link_local()
                || (a.octets()[0] == 100 && (64..128).contains(&a.octets()[1]))
        }
        std::net::IpAddr::V6(a) => {
            a.is_loopback() || a.is_unique_local() || a.is_unicast_link_local()
        }
    }
}
/// Whether `url` is plain `http` to a host on the internet, where the
/// credential would travel readable (reference `plain_internet_address`).
/// Private ranges, the shared 100.64.0.0/10 range (Tailscale), home-network
/// suffixes and names resolving only to such addresses are not; a name that
/// cannot be resolved counts as internet.
pub(super) async fn plain_internet(url: &str) -> bool {
    let Ok(url) = Url::parse(url) else {
        return false;
    };
    if url.scheme() != "http" {
        return false;
    }
    let host = match url.host() {
        Some(url::Host::Ipv4(a)) => return !private_ip(a.into()),
        Some(url::Host::Ipv6(a)) => return !private_ip(a.into()),
        Some(url::Host::Domain(d)) => d.to_ascii_lowercase(),
        None => return false,
    };
    const SUFFIXES: [&str; 7] = [
        ".local",
        ".lan",
        ".home",
        ".home.arpa",
        ".internal",
        ".localdomain",
        ".ts.net",
    ];
    if !host.contains('.') || SUFFIXES.iter().any(|s| host.ends_with(s)) {
        return false;
    }
    let found = tokio::time::timeout(
        Duration::from_secs(5),
        tokio::net::lookup_host((host.as_str(), 80)),
    )
    .await;
    match found {
        Ok(Ok(addresses)) => {
            let all: Vec<_> = addresses.map(|a| a.ip()).collect();
            all.is_empty() || !all.into_iter().all(private_ip)
        }
        _ => true,
    }
}
