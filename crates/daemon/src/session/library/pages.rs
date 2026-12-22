//! A loopback web server for the offline library's own pages, so the article
//! view (`ArticleWebView.qml`) can show them as their site looks. Port of the
//! reference `offline_pages.py`.
//!
//! A web view loads pages over HTTP and cannot send the daemon's bearer token,
//! and the daemon refuses browser requests on purpose, so the pages come from
//! this separate, read-only server:
//! - it listens on `127.0.0.1` on a free port, started on first `url` and kept
//!   for the daemon's life;
//! - every address starts with a random token and names the archive by its
//!   book (`/<token>/<book>/<entry>`). Only `GET /library/page` hands the token
//!   out, and a request whose `Host` is not this address is refused;
//! - the rest of the path is the archive entry, percent-decoded once; pages
//!   link their style sheets and pictures relatively, which therefore resolve
//!   to the same archive;
//! - only `GET` and `HEAD`. An entry stored uncompressed (pictures, videos, PDF
//!   books) is located in the archive (`zim::locate`) and streamed from the
//!   file in 256 KiB pieces, honouring a single `Range`. Anything else comes
//!   whole from `reader::entry`, and an HTML page gets `FIT_STYLE` so it stays
//!   within the view's width;
//! - every answer carries a Content-Security-Policy allowing nothing from
//!   outside this server, so reading never contacts the internet.
//!
//! Requests run on the daemon's Tokio runtime; file reads run on blocking
//! threads. A viewer that goes away mid-file ends that answer quietly.
use super::{reader, shelf, zim};
use crate::session::Session;
use axum::{
    Router,
    body::{Body, Bytes},
    extract::State,
    http::{Method, Request, Response, StatusCode, header},
};
use std::{
    net::Ipv4Addr,
    sync::{Arc, OnceLock, Weak},
};

const CHUNK: u64 = 256 * 1024;
const FIT_STYLE: &[u8] = b"<style id=\"happy-bot-fit\">html,body{max-width:100%;overflow-x:hidden}img{max-width:100%;height:auto}table{max-width:100%}.wikitable{display:block;overflow-x:auto}</style>";
const POLICY: &str = "default-src 'self' 'unsafe-inline' 'unsafe-eval' data: blob:; img-src 'self' data: blob:; connect-src 'self'; frame-src 'self'; form-action 'none'";

struct Server {
    port: u16,
    token: String,
    session: Weak<Session>,
}
static SERVER: OnceLock<Result<Arc<Server>, String>> = OnceLock::new();

/// The first and last byte a `Range` header asks for of `size` bytes, `None`
/// for the whole file, or `Err` when it starts beyond the end.
pub(super) fn byte_range(text: &str, size: u64) -> Result<Option<(u64, u64)>, ()> {
    let Some((first, last)) = text
        .trim()
        .strip_prefix("bytes=")
        .and_then(|r| r.split_once('-'))
    else {
        return Ok(None);
    };
    let digits = |s: &str| s.chars().all(|c| c.is_ascii_digit());
    if !digits(first) || !digits(last) || size == 0 || (first.is_empty() && last.is_empty()) {
        return Ok(None);
    }
    let number = |s: &str| s.parse::<u64>().unwrap_or(u64::MAX);
    if first.is_empty() {
        let tail = number(last);
        if tail == 0 {
            return Err(());
        }
        return Ok(Some((size.saturating_sub(tail), size - 1)));
    }
    let start = number(first);
    if start >= size {
        return Err(());
    }
    if !last.is_empty() && number(last) < start {
        return Ok(None);
    }
    let end = if last.is_empty() {
        size - 1
    } else {
        number(last).min(size - 1)
    };
    Ok(Some((start, end)))
}
/// `page` with `FIT_STYLE` at the end of its head, or its start without one.
pub(super) fn fit(page: &[u8]) -> Vec<u8> {
    let at = page.windows(7).position(|w| w == b"</head>").unwrap_or(0);
    [&page[..at], FIT_STYLE, &page[at..]].concat()
}
fn encode(text: &str, safe: &str) -> String {
    let mut out = String::new();
    for b in text.bytes() {
        if b.is_ascii_alphanumeric() || safe.as_bytes().contains(&b) {
            out.push(b as char)
        } else {
            out.push_str(&format!("%{b:02X}"))
        }
    }
    out
}

fn respond(
    status: StatusCode,
    mime: &str,
    length: u64,
    extra: &[(&str, String)],
    body: Body,
) -> Response<Body> {
    let charset = if mime.starts_with("text/") && !mime.contains("charset") {
        "; charset=utf-8"
    } else {
        ""
    };
    let mut response = Response::builder()
        .status(status)
        .header(header::CONTENT_TYPE, format!("{mime}{charset}"))
        .header(header::CONTENT_LENGTH, length)
        .header("Content-Security-Policy", POLICY)
        .header("X-Content-Type-Options", "nosniff")
        .header(header::CACHE_CONTROL, "private, max-age=3600");
    for (name, value) in extra {
        response = response.header(*name, value);
    }
    response.body(body).unwrap_or_else(|_| missing())
}
fn missing() -> Response<Body> {
    let mut response = Response::new(Body::empty());
    *response.status_mut() = StatusCode::NOT_FOUND;
    response
}
fn stream(found: zim::Located, first: u64, last: u64) -> Body {
    let state = (found, first, last + 1);
    let chunks = futures_util::stream::unfold(state, |(found, at, end)| async move {
        if at >= end {
            return None;
        }
        let length = CHUNK.min(end - at);
        let path = found.archive.clone();
        let offset = found.offset + at;
        let piece = tokio::task::spawn_blocking(move || {
            use std::os::unix::fs::FileExt;
            let mut data = vec![0; length as usize];
            std::fs::File::open(path)?.read_exact_at(&mut data, offset)?;
            Ok::<_, std::io::Error>(Bytes::from(data))
        })
        .await
        .unwrap_or_else(|e| Err(std::io::Error::other(e)));
        Some((piece, (found, at + length, end)))
    });
    Body::from_stream(chunks)
}

async fn answer(State(server): State<Arc<Server>>, req: Request<Body>) -> Response<Body> {
    let host = format!("127.0.0.1:{}", server.port);
    let prefix = format!("/{}/", server.token);
    let path = req.uri().path();
    let body = req.method() == Method::GET;
    if !(body || req.method() == Method::HEAD)
        || req
            .headers()
            .get(header::HOST)
            .and_then(|h| h.to_str().ok())
            != Some(&host)
    {
        return missing();
    }
    let Some((book, entry)) = path.strip_prefix(&prefix).and_then(|r| r.split_once('/')) else {
        return missing();
    };
    if entry.is_empty() || !shelf::valid_book(book) {
        return missing();
    }
    let Some(session) = server.session.upgrade() else {
        return missing();
    };
    let entry = super::percent_decode(entry);
    let range = req
        .headers()
        .get(header::RANGE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .to_owned();
    if let Ok(archive) = reader::archive_for(&session.settings().value, book) {
        let (file, name) = (archive.path.clone(), entry.clone());
        let found = tokio::task::spawn_blocking(move || zim::locate(&file, &name).ok().flatten())
            .await
            .ok()
            .flatten()
            .filter(|f| !f.mime.starts_with("text/html"));
        if let Some(found) = found {
            let (size, mime) = (found.size, found.mime.clone());
            let Ok(asked) = byte_range(&range, size) else {
                return respond(
                    StatusCode::RANGE_NOT_SATISFIABLE,
                    &mime,
                    0,
                    &[("Content-Range", format!("bytes */{size}"))],
                    Body::empty(),
                );
            };
            let (first, last) = asked.unwrap_or((0, size.saturating_sub(1)));
            let length = if size == 0 { 0 } else { last - first + 1 };
            let mut extra = vec![("Accept-Ranges", "bytes".to_owned())];
            if asked.is_some() {
                extra.push(("Content-Range", format!("bytes {first}-{last}/{size}")));
            }
            let status = if asked.is_some() {
                StatusCode::PARTIAL_CONTENT
            } else {
                StatusCode::OK
            };
            let content = if body && length > 0 {
                stream(found, first, last)
            } else {
                Body::empty()
            };
            return respond(status, &mime, length, &extra, content);
        }
    }
    let Ok((data, mime)) = reader::entry(&session, book, &entry).await else {
        return missing();
    };
    let data = if mime.starts_with("text/html") {
        fit(&data)
    } else {
        data
    };
    let length = data.len() as u64;
    respond(
        StatusCode::OK,
        &mime,
        length,
        &[],
        if body {
            Body::from(data)
        } else {
            Body::empty()
        },
    )
}

async fn start(session: &Arc<Session>) -> Result<Arc<Server>, String> {
    let listener = tokio::net::TcpListener::bind((Ipv4Addr::LOCALHOST, 0))
        .await
        .map_err(|e| e.to_string())?;
    let port = listener.local_addr().map_err(|e| e.to_string())?.port();
    let token = crate::session::make_token().map_err(|e| e.to_string())?;
    let server = Arc::new(Server {
        port,
        token,
        session: Arc::downgrade(session),
    });
    let app = Router::new().fallback(answer).with_state(server.clone());
    tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });
    Ok(server)
}
/// The address of `entry`'s page in `book`'s archive, starting the server on
/// first use.
pub(super) async fn url(session: &Arc<Session>, book: &str, entry: &str) -> Result<String, String> {
    static STARTING: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
    let _one = STARTING.lock().await;
    if SERVER.get().is_none() {
        let started = start(session).await;
        let _ = SERVER.set(started);
    }
    let server = SERVER.get().unwrap().clone()?;
    Ok(format!(
        "http://127.0.0.1:{}/{}/{}/{}",
        server.port,
        server.token,
        encode(book, "._-"),
        encode(entry, "/(),_-.~")
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ranges_follow_the_reference() {
        assert_eq!(byte_range("", 10), Ok(None));
        assert_eq!(byte_range("bytes=0-", 10), Ok(Some((0, 9))));
        assert_eq!(byte_range("bytes=2-4", 10), Ok(Some((2, 4))));
        assert_eq!(byte_range("bytes=2-40", 10), Ok(Some((2, 9))));
        assert_eq!(byte_range("bytes=-3", 10), Ok(Some((7, 9))));
        assert_eq!(byte_range("bytes=-30", 10), Ok(Some((0, 9))));
        assert_eq!(byte_range("bytes=5-2", 10), Ok(None));
        assert_eq!(byte_range("bytes=0-1,4-5", 10), Ok(None));
        assert_eq!(byte_range("bytes=10-", 10), Err(()));
        assert_eq!(byte_range("bytes=-0", 10), Err(()));
        assert_eq!(byte_range("bytes=0-", 0), Ok(None));
    }

    #[test]
    fn pages_get_the_fit_style_in_their_head() {
        let page = fit(b"<html><head><title>x</title></head><body>y</body></html>");
        let text = String::from_utf8(page).unwrap();
        assert!(text.find("happy-bot-fit").unwrap() < text.find("</head>").unwrap());
        assert!(fit(b"plain").starts_with(b"<style id=\"happy-bot-fit\">"));
        assert_eq!(
            encode("Zürich (x),a b", "/(),_-.~"),
            "Z%C3%BCrich%20(x),a%20b"
        );
    }
}
