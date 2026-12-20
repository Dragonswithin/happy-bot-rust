//! The one way picture code talks to an image service: bounded requests to
//! the configured origin, with the reference `picture_services.py` wording for
//! every failure.
//!
//! The user's own generator (`own_server`) is asked through
//! `network::client`: no proxy, no redirects. An online service must resolve
//! only to public addresses; the resolved addresses are pinned into the
//! client, so a later DNS answer cannot point the request (and its key) at
//! this computer or the local network. Redirects are never followed, unlike
//! the reference, which followed checked public hops.
//!
//! Replies are read up to `MAX_REPLY_BYTES`; an error body contributes at most
//! 300 characters of detail. The key is sent only as a header and never
//! appears in a message. Every call is async and bounded by its timeout.
use super::super::{
    accounting::Charge,
    api::{Fault, Result},
    network,
};
use happy_bot_core::schema::Pictures;
use reqwest::{Client, RequestBuilder, StatusCode};
use serde_json::Value;
use std::{
    net::{IpAddr, SocketAddr},
    time::Duration,
};
use url::Url;

pub(super) const LOCAL_TIMEOUT: Duration = Duration::from_secs(900);
pub(super) const ONLINE_TIMEOUT: Duration = Duration::from_secs(240);
const MAX_REPLY_BYTES: usize = 64 * 1024 * 1024;

pub(super) fn invalid(message: impl Into<String>) -> Fault {
    Fault::invalid(message)
}
pub(super) fn timeout(p: &Pictures) -> Duration {
    if p.own_server {
        LOCAL_TIMEOUT
    } else {
        ONLINE_TIMEOUT
    }
}
fn public(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(a) => {
            !(a.is_loopback()
                || a.is_private()
                || a.is_link_local()
                || a.is_unspecified()
                || a.is_broadcast()
                || a.is_multicast()
                || a.is_documentation()
                || a.octets()[0] == 100 && (64..128).contains(&a.octets()[1]))
        }
        IpAddr::V6(a) => {
            if let Some(v4) = a.to_ipv4_mapped() {
                return public(IpAddr::V4(v4));
            }
            !(a.is_loopback()
                || a.is_unspecified()
                || a.is_multicast()
                || a.is_unique_local()
                || a.is_unicast_link_local())
        }
    }
}
async fn client(p: &Pictures, url: &Url, deadline: Duration) -> Result<Client> {
    if p.own_server {
        return network::client(url, deadline);
    }
    let host = url
        .host_str()
        .ok_or_else(|| invalid("Type the service's address, such as http://127.0.0.1:1234."))?
        .trim_matches(['[', ']'])
        .to_owned();
    let port = url.port_or_known_default().unwrap_or(443);
    let refused = || {
        invalid(format!(
            "The image service did not answer at {}: it is not a public address. Choose \"your own generator\" for a service on this computer or network.",
            p.url
        ))
    };
    let addrs: Vec<SocketAddr> = tokio::net::lookup_host((host.as_str(), port))
        .await
        .map_err(|_| {
            invalid(format!(
                "The image service did not answer at {}: its name could not be found.",
                p.url
            ))
        })?
        .collect();
    if addrs.is_empty() || addrs.iter().any(|a| !public(a.ip())) {
        return Err(refused());
    }
    Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(deadline)
        .connect_timeout(Duration::from_secs(15))
        .resolve_to_addrs(&host, &addrs)
        .build()
        .map_err(|_| Fault::failed("Could not start the network client."))
}
/// Bearer authorization when a key is set.
pub(super) fn bearer(p: &Pictures, request: RequestBuilder) -> RequestBuilder {
    if p.api_key.is_empty() {
        request
    } else {
        request.bearer_auth(&p.api_key)
    }
}
fn detail(raw: &[u8]) -> String {
    let text = match serde_json::from_slice::<Value>(raw) {
        Ok(found) => {
            let error = found.get("error").unwrap_or(&found);
            match error {
                Value::Object(_) => error
                    .get("message")
                    .or_else(|| error.get("error"))
                    .map_or_else(
                        || error.to_string(),
                        |m| m.as_str().map_or_else(|| m.to_string(), str::to_owned),
                    ),
                Value::String(s) => s.clone(),
                Value::Null => String::new(),
                other => other.to_string(),
            }
        }
        Err(_) => String::from_utf8_lossy(raw)
            .trim()
            .chars()
            .take(200)
            .collect(),
    };
    text.chars().take(300).collect()
}
fn with(detail: &str, open: &str, close: &str) -> String {
    if detail.is_empty() {
        String::new()
    } else {
        format!("{open}{detail}{close}")
    }
}
async fn failure(status: StatusCode, mut reply: reqwest::Response) -> Fault {
    let mut raw = Vec::new();
    while raw.len() < 20_000 {
        match reply.chunk().await {
            Ok(Some(chunk)) => raw.extend_from_slice(&chunk),
            _ => break,
        }
    }
    raw.truncate(20_000);
    let detail = detail(&raw);
    let code = status.as_u16();
    invalid(match code {
        401 | 403 => format!(
            "The image service did not accept the key. Check it in the setup wizard's Image generation step.{}",
            with(&detail, " (", ")")
        ),
        402 => format!(
            "The image service says the account has no credit left.{}",
            with(&detail, " (", ")")
        ),
        429 => {
            "The image service is busy or the account's limit was reached; try again later.".into()
        }
        _ => format!(
            "The image service could not make the picture ({code}{}).",
            with(&detail, ": ", "")
        ),
    })
}
/// Only a generation request can incur a new charge. Polling and downloads
/// must not release a reservation for an already accepted generation.
pub(super) async fn send(
    p: &Pictures,
    url: &str,
    deadline: Duration,
    mut charge: Option<&mut Charge>,
    build: impl FnOnce(&Client, Url) -> RequestBuilder,
) -> Result<Vec<u8>> {
    let target = network::endpoint(url)
        .map_err(|_| invalid("Type the service's address, such as http://127.0.0.1:1234."))?;
    let http = client(p, &target, deadline).await?;
    let request = build(&http, target);
    if let Some(charge) = &mut charge {
        charge.dispatched();
    }
    let mut reply = match request.send().await {
        Ok(reply) => reply,
        Err(e) => {
            if (e.is_connect() || e.is_builder())
                && let Some(charge) = charge
            {
                charge.rejected().await?;
            }
            let reason = if e.is_timeout() {
                "it took too long"
            } else {
                "the connection failed"
            };
            return Err(invalid(format!(
                "The image service did not answer at {}: {reason}.",
                p.url
            )));
        }
    };
    let status = reply.status();
    if !status.is_success() {
        if let Some(charge) = charge {
            charge.rejected().await?;
        }
        return Err(failure(status, reply).await);
    }
    let mut out = Vec::new();
    loop {
        match reply.chunk().await {
            Ok(Some(chunk)) => {
                if out.len() + chunk.len() > MAX_REPLY_BYTES {
                    return Err(invalid("The image service's answer was too large."));
                }
                out.extend_from_slice(&chunk);
            }
            Ok(None) => return Ok(out),
            Err(_) => {
                return Err(invalid(format!(
                    "The image service did not answer at {}: the answer was cut off.",
                    p.url
                )));
            }
        }
    }
}
/// A JSON answer; anything else is refused in the reference's words.
pub(super) fn parse(raw: &[u8]) -> Result {
    if raw.is_empty() {
        return Ok(Value::Null);
    }
    serde_json::from_slice(raw)
        .map_err(|_| invalid("The image service answered with something that is not JSON."))
}
/// GET `url` and parse JSON.
pub(super) async fn get_json(
    p: &Pictures,
    url: &str,
    headers: &[(&str, &str)],
    deadline: Duration,
) -> Result {
    let raw = send(p, url, deadline, None, |c, u| {
        let mut r = bearer(p, c.get(u).header("Accept", "application/json"));
        for (k, v) in headers {
            r = r.header(*k, *v);
        }
        r
    })
    .await?;
    parse(&raw)
}
/// POST JSON to `url` and parse JSON.
pub(super) async fn post_json(
    p: &Pictures,
    charge: &mut Charge,
    url: &str,
    body: &Value,
    headers: &[(&str, &str)],
    deadline: Duration,
    auth: bool,
) -> Result {
    let raw = send(p, url, deadline, Some(charge), |c, u| {
        let mut r = c.post(u).header("Accept", "application/json").json(body);
        if auth {
            r = bearer(p, r);
        }
        for (k, v) in headers {
            r = r.header(*k, *v);
        }
        r
    })
    .await?;
    parse(&raw)
}
/// A multipart form body with text `fields` and `(field, file name, bytes)`.
pub(super) fn multipart(
    fields: &[(&str, String)],
    files: &[(&str, String, &[u8])],
) -> Result<(Vec<u8>, String)> {
    let boundary = format!("happybot{}", &super::super::store::random_id()?[..24]);
    let mut body = Vec::new();
    for (name, value) in fields {
        body.extend_from_slice(
            format!(
                "--{boundary}\r\nContent-Disposition: form-data; name=\"{name}\"\r\n\r\n{value}\r\n"
            )
            .as_bytes(),
        );
    }
    for (name, file, data) in files {
        body.extend_from_slice(
            format!(
                "--{boundary}\r\nContent-Disposition: form-data; name=\"{name}\"; filename=\"{file}\"\r\nContent-Type: {}\r\n\r\n",
                mime(data)
            )
            .as_bytes(),
        );
        body.extend_from_slice(data);
        body.extend_from_slice(b"\r\n");
    }
    body.extend_from_slice(format!("--{boundary}--\r\n").as_bytes());
    Ok((body, format!("multipart/form-data; boundary={boundary}")))
}
pub(super) fn mime(data: &[u8]) -> &'static str {
    if data.starts_with(b"\xff\xd8") {
        "image/jpeg"
    } else if data.starts_with(b"RIFF") {
        "image/webp"
    } else {
        "image/png"
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_public_addresses_are_online() {
        for private in [
            "127.0.0.1",
            "10.0.0.2",
            "192.168.1.20",
            "169.254.1.1",
            "100.64.0.1",
            "::1",
            "fd00::1",
            "fe80::1",
            "::ffff:127.0.0.1",
            "0.0.0.0",
        ] {
            assert!(!public(private.parse().unwrap()), "{private}");
        }
        for open in ["8.8.8.8", "2606:4700::1111"] {
            assert!(public(open.parse().unwrap()), "{open}");
        }
    }
    #[test]
    fn error_details_are_short_and_plain() {
        assert_eq!(detail(br#"{"error":{"message":"Bad size"}}"#), "Bad size");
        assert_eq!(detail(br#"{"error":"nope"}"#), "nope");
        assert_eq!(detail(b"  plain text  "), "plain text");
        assert_eq!(detail(&[b'x'; 5000]).len(), 200);
        let (body, kind) = multipart(
            &[("prompt", "a fox".into())],
            &[("image[]", "p.png".into(), b"\x89PNGdata")],
        )
        .unwrap();
        let text = String::from_utf8_lossy(&body);
        assert!(kind.starts_with("multipart/form-data; boundary=happybot"));
        assert!(text.contains("name=\"image[]\"; filename=\"p.png\"\r\nContent-Type: image/png"));
    }
}
