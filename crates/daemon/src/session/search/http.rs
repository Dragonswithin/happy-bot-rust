//! Short-lived Streamable HTTP MCP requests. Only the configured origin gets
//! the user's headers. Local Only resolves literal loopback addresses directly.
use super::{MAX_REPLY, Outcome, PROTOCOL, Problem, initialize, initialized, request, result};
use happy_bot_core::schema::ToolServer;
use serde_json::Value;
use std::{
    io::{BufRead, BufReader, Read},
    net::{IpAddr, Ipv4Addr, SocketAddr},
    time::{Duration, Instant},
};
use ureq::{
    Agent,
    config::Config,
    http::{HeaderMap, HeaderName, HeaderValue, Uri},
    unversioned::{
        resolver::{ResolvedSocketAddrs, Resolver},
        transport::{DefaultConnector, NextTimeout},
    },
};

const FAILED: Problem = Problem::failed("Could not reach the configured HTTP file index.");
const INVALID: Problem =
    Problem::failed("The file index returned an invalid or oversized HTTP reply.");
const HEADERS: Problem = Problem::invalid("Check the HTTP file index headers.");

#[derive(Debug)]
struct Loopback;
impl Resolver for Loopback {
    fn resolve(
        &self,
        uri: &Uri,
        _: &Config,
        _: NextTimeout,
    ) -> Result<ResolvedSocketAddrs, ureq::Error> {
        let port = uri
            .port_u16()
            .unwrap_or(if uri.scheme_str() == Some("https") {
                443
            } else {
                80
            });
        let host = uri.host().ok_or(ureq::Error::HostNotFound)?;
        let ip = if host.eq_ignore_ascii_case("localhost") {
            IpAddr::V4(Ipv4Addr::LOCALHOST)
        } else {
            host.trim_matches(['[', ']'])
                .parse()
                .map_err(|_| ureq::Error::HostNotFound)?
        };
        if !ip.is_loopback() {
            return Err(ureq::Error::HostNotFound);
        }
        let mut addresses = self.empty();
        addresses.push(SocketAddr::new(ip, port));
        Ok(addresses)
    }
}

// Return as soon as the matching event arrives, even on a connection kept open
// by the server. Events and progress notifications share one response budget.
fn event_stream(reader: impl Read, id: u32) -> Outcome<Value> {
    let mut input = BufReader::new(reader.take(MAX_REPLY as u64 + 1));
    let mut event = String::new();
    let mut size = 0;
    let mut line = String::new();
    loop {
        line.clear();
        let n = input.read_line(&mut line).map_err(|_| INVALID)?;
        size += n;
        if size > MAX_REPLY {
            return Err(INVALID);
        }
        let line = line.trim_end_matches(['\r', '\n']);
        if let Some(data) = line.strip_prefix("data:") {
            event.push_str(data.trim_start());
            event.push('\n');
        } else if line.is_empty() {
            if let Ok(message) = serde_json::from_str::<Value>(&event)
                && message["id"] == id
            {
                return result(message, id);
            }
            event.clear();
        }
        if n == 0 {
            return Err(INVALID);
        }
    }
}
fn headers(server: &ToolServer) -> Outcome<HeaderMap> {
    let mut headers = HeaderMap::new();
    for (k, v) in &server.headers {
        let key = HeaderName::from_bytes(k.as_bytes()).map_err(|_| HEADERS)?;
        if matches!(
            key.as_str(),
            "host"
                | "connection"
                | "content-length"
                | "content-type"
                | "transfer-encoding"
                | "accept"
                | "mcp-session-id"
                | "mcp-protocol-version"
                | "proxy-authorization"
                | "upgrade"
        ) {
            return Err(HEADERS);
        }
        headers.insert(key, HeaderValue::from_str(v).map_err(|_| HEADERS)?);
    }
    headers.insert(
        "accept",
        HeaderValue::from_static("application/json, text/event-stream"),
    );
    headers.insert("mcp-protocol-version", HeaderValue::from_static(PROTOCOL));
    Ok(headers)
}

pub(super) fn call(server: &ToolServer, local_only: bool, params: Value) -> Outcome<Value> {
    let config = Agent::config_builder()
        .proxy(None)
        .max_redirects(0)
        .http_status_as_error(false)
        .timeout_global(Some(Duration::from_secs(4)))
        .build();
    let agent = if local_only {
        Agent::with_parts(config, DefaultConnector::default(), Loopback)
    } else {
        config.into()
    };
    let deadline = Instant::now() + Duration::from_secs(4);
    let mut headers = headers(server)?;
    let mut post = |message: Value, id: Option<u32>| -> Outcome<Value> {
        let remaining = deadline
            .checked_duration_since(Instant::now())
            .ok_or(FAILED)?;
        let mut req = agent
            .post(&server.url)
            .config()
            .timeout_global(Some(remaining))
            .build()
            .header("Content-Type", "application/json");
        for (k, v) in &headers {
            req = req.header(k, v);
        }
        let mut reply = req.send(message.to_string()).map_err(|_| FAILED)?;
        if !reply.status().is_success() {
            return Err(Problem::failed(
                "The HTTP file index rejected the request. Check its URL and headers.",
            ));
        }
        if let Some(session) = reply.headers().get("mcp-session-id") {
            if session.len() > 1024 {
                return Err(INVALID);
            }
            headers.insert("mcp-session-id", session.clone());
        }
        let Some(id) = id else {
            return Ok(Value::Null);
        };
        if reply
            .headers()
            .get("content-type")
            .and_then(|v| v.to_str().ok())
            .is_some_and(|v| {
                v.split(';')
                    .next()
                    .unwrap_or("")
                    .trim()
                    .eq_ignore_ascii_case("text/event-stream")
            })
        {
            return event_stream(reply.body_mut().as_reader(), id);
        }
        let bytes = reply
            .body_mut()
            .with_config()
            .limit(MAX_REPLY as u64)
            .read_to_vec()
            .map_err(|_| INVALID)?;
        result(serde_json::from_slice(&bytes).map_err(|_| INVALID)?, id)
    };
    let answer = (|| {
        post(initialize(), Some(1))?;
        post(initialized(), None)?;
        post(request(params), Some(2))
    })();
    if headers.contains_key("mcp-session-id") {
        let mut req = agent
            .delete(&server.url)
            .config()
            .timeout_global(Some(Duration::from_millis(200)))
            .build();
        for (k, v) in &headers {
            req = req.header(k, v);
        }
        let _ = req.call();
    }
    answer
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn ignores_notifications_and_joins_sse_data_lines() {
        let bytes=b"data: {\"method\":\"progress\"}\r\n\r\ndata: {\"id\":2,\ndata: \"jsonrpc\":\"2.0\",\"result\":{\"content\":[]}}\n\n";
        assert_eq!(
            event_stream(&bytes[..], 2).unwrap()["content"],
            serde_json::json!([])
        );
        assert!(event_stream(&bytes[..], 1).is_err());
    }
}
