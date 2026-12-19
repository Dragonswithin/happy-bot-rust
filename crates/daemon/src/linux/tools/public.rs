//! Fetch public internet documents for `read_web_page`, the maps tools and the weather.
//! Port of the public mode of the KDE reference's `network.urlopen`.
//!
//! Only http(s) addresses without credentials are fetched, and only from global unicast
//! addresses: loopback, private, link-local, shared (100.64.0.0/10), documentation,
//! multicast, reserved and IPv6 transition ranges that can wrap a private IPv4 address are
//! refused. Each host is resolved here, every resolved address is checked, and the request is
//! pinned to those addresses (`resolve_to_addrs`), so DNS cannot swap in a private address
//! between the check and the connection. Proxies are never used. With `follow`, redirects are
//! followed by hand up to `MAX_REDIRECTS`, each hop checked the same way; without it, a
//! redirect is refused, which keeps a fixed service origin-bound.
//!
//! Errors are short user-facing strings that callers prefix ("the page could not be fetched:
//! …"). Bodies are capped at the caller's byte limit. Callers check Local Only before calling.
//!
//! Debug builds only: `HAPPY_BOT_TEST_PUBLIC_ORIGIN` (an `http://127.0.0.1:PORT` origin) lets
//! process tests serve fixtures. `service` rebases fixed service addresses onto it and that
//! exact origin passes the address check. Release builds compile this out.
use reqwest::header::{HeaderMap, HeaderName, HeaderValue};
use std::{
    net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr},
    time::Duration,
};
use url::Url;

const MAX_REDIRECTS: usize = 10;

pub(super) struct Document {
    pub url: String,
    /// The media type without parameters, lowercase ("text/html").
    pub kind: String,
    pub data: Vec<u8>,
}

fn v4_global(ip: Ipv4Addr) -> bool {
    let [a, b, c, _] = ip.octets();
    !(ip.is_private()
        || ip.is_loopback()
        || ip.is_link_local()
        || ip.is_broadcast()
        || ip.is_documentation()
        || ip.is_unspecified()
        || ip.is_multicast()
        || a == 0
        || a >= 240
        || a == 100 && (64..128).contains(&b)
        || a == 198 && (18..20).contains(&b)
        || a == 192 && b == 0 && c == 0)
}

fn v6_global(ip: Ipv6Addr) -> bool {
    let s = ip.segments();
    // Global unicast is 2000::/3. Within it, refuse documentation, 6to4, Teredo and the
    // other IETF protocol assignments in 2001::/23, which can encapsulate an IPv4 target.
    (s[0] & 0xe000) == 0x2000
        && !(s[0] == 0x2001 && s[1] == 0x0db8)
        && s[0] != 0x2002
        && !(s[0] == 0x2001 && s[1] < 0x0200)
        && !(s[0] == 0x0064 && s[1] == 0xff9b)
}

/// Whether an address may be contacted for a public page.
pub(super) fn global(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => v4_global(v4),
        IpAddr::V6(v6) => v6.to_ipv4_mapped().map_or_else(|| v6_global(v6), v4_global),
    }
}

#[cfg(debug_assertions)]
fn fixture() -> Option<Url> {
    std::env::var("HAPPY_BOT_TEST_PUBLIC_ORIGIN")
        .ok()
        .and_then(|v| Url::parse(&v).ok())
}
#[cfg(not(debug_assertions))]
fn fixture() -> Option<Url> {
    None
}

/// A fixed service address, rebased onto the test fixture origin in debug test runs.
pub(super) fn service(address: &str) -> String {
    match (fixture(), Url::parse(address)) {
        (Some(base), Ok(mut url)) => {
            let _ = url.set_scheme(base.scheme());
            let _ = url.set_host(base.host_str());
            let _ = url.set_port(base.port());
            url.into()
        }
        _ => address.to_owned(),
    }
}

fn checked(url: &Url) -> Result<(), String> {
    if !matches!(url.scheme(), "http" | "https")
        || !url.has_host()
        || !url.username().is_empty()
        || url.password().is_some()
        || url.port() == Some(0)
    {
        return Err("A valid public HTTP or HTTPS address is required.".into());
    }
    Ok(())
}

async fn addresses(url: &Url) -> Result<Vec<SocketAddr>, String> {
    let port = url.port_or_known_default().unwrap_or(80);
    let found: Vec<SocketAddr> = match url.host() {
        Some(url::Host::Ipv4(ip)) => vec![SocketAddr::new(ip.into(), port)],
        Some(url::Host::Ipv6(ip)) => vec![SocketAddr::new(ip.into(), port)],
        Some(url::Host::Domain(name)) => tokio::net::lookup_host((name, port))
            .await
            .map_err(|_| "The address could not be resolved.".to_owned())?
            .collect(),
        None => Vec::new(),
    };
    let test = fixture().is_some_and(|f| f.origin() == url.origin());
    if found.is_empty() || !test && found.iter().any(|a| !global(a.ip())) {
        return Err("The resolved address is outside the allowed network.".into());
    }
    Ok(found)
}

/// GET `address` from a public host and read at most `limit` bytes of the body.
pub(super) async fn get(
    address: &str,
    headers: &[(&str, &str)],
    limit: usize,
    seconds: u64,
    follow: bool,
) -> Result<Document, String> {
    let mut url = Url::parse(address)
        .map_err(|_| "A valid public HTTP or HTTPS address is required.".to_owned())?;
    let mut map = HeaderMap::new();
    for (k, v) in headers {
        if let (Ok(k), Ok(v)) = (HeaderName::try_from(*k), HeaderValue::try_from(*v)) {
            map.insert(k, v);
        }
    }
    for _ in 0..=MAX_REDIRECTS {
        checked(&url)?;
        let addrs = addresses(&url).await?;
        let mut builder = reqwest::Client::builder()
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .timeout(Duration::from_secs(seconds))
            .connect_timeout(Duration::from_secs(seconds.min(12)));
        if let Some(url::Host::Domain(name)) = url.host() {
            builder = builder.resolve_to_addrs(name, &addrs);
        }
        let client = builder
            .build()
            .map_err(|_| "Could not start the network client.".to_owned())?;
        let mut response = client
            .get(url.clone())
            .headers(map.clone())
            .send()
            .await
            .map_err(|e| {
                if e.is_timeout() {
                    "timed out".to_owned()
                } else {
                    "the connection failed".to_owned()
                }
            })?;
        let status = response.status();
        if status.is_redirection() {
            let next = response
                .headers()
                .get("location")
                .and_then(|v| v.to_str().ok())
                .and_then(|v| url.join(v).ok());
            match next {
                Some(next) if follow => {
                    url = next;
                    continue;
                }
                _ => return Err("Redirect to a different service was refused.".into()),
            }
        }
        if !status.is_success() {
            return Err(format!(
                "HTTP Error {}: {}",
                status.as_u16(),
                status.canonical_reason().unwrap_or("")
            ));
        }
        let kind = response
            .headers()
            .get("content-type")
            .and_then(|v| v.to_str().ok())
            .unwrap_or("text/plain")
            .split(';')
            .next()
            .unwrap_or_default()
            .trim()
            .to_lowercase();
        let mut data = Vec::new();
        while let Some(chunk) = response
            .chunk()
            .await
            .map_err(|_| "the connection failed".to_owned())?
        {
            data.extend_from_slice(&chunk);
            if data.len() > limit {
                break;
            }
        }
        return Ok(Document {
            url: url.into(),
            kind,
            data,
        });
    }
    Err("There were too many redirects.".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_global_addresses_pass() {
        for ip in [
            "127.0.0.1",
            "10.1.2.3",
            "172.16.0.1",
            "192.168.1.1",
            "100.64.0.1",
            "169.254.1.1",
            "0.0.0.0",
            "224.0.0.1",
            "198.18.0.1",
            "::1",
            "fe80::1",
            "fd00::1",
            "::ffff:10.0.0.1",
            "2002:0a00:0001::1",
            "2001:0000::1",
            "2001:db8::1",
            "64:ff9b::a00:1",
        ] {
            assert!(!global(ip.parse().unwrap()), "{ip}");
        }
        for ip in [
            "93.184.216.34",
            "1.1.1.1",
            "2606:4700::1111",
            "::ffff:1.1.1.1",
        ] {
            assert!(global(ip.parse().unwrap()), "{ip}");
        }
    }
}
