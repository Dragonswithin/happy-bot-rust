//! `read_web_page` and `browser_bookmarks`. Port of the KDE reference's `tools/finding.py`.
//!
//! `read_web_page` fetches one public http(s) document through `public::get`, which refuses
//! loopback and private-network hosts for the first address and every redirect, so a page
//! cannot reach the user's own services. HTML becomes its title and readable text (`page_text`:
//! scripts, styles, navigation, headers, footers and forms dropped); a PDF goes through
//! `pdftotext` under `prlimit` memory and CPU limits; other text and JSON pass through. The
//! text is cut at `MAX_PAGE_CHARS`. It is not offered, and refuses to run, under Local Only.
//!
//! `browser_bookmarks` lists bookmarks from every browser profile `browsers::marked` finds
//! (Firefox and Chromium families and Ladybird, native or Flatpak; databases read from a
//! private copy; web addresses only) whose title or address contains every word asked for.
//! Both tools are `read`.
use super::super::browsers;
#[cfg(target_os = "linux")]
use super::super::process;
use super::{Fault, Result, Value, public};
use regex::Regex;
use std::sync::LazyLock;

const MAX_LISTED: usize = 40;
const MAX_PAGE_CHARS: usize = 15_000;
const MAX_DOWNLOAD_BYTES: usize = 8_000_000;
const SKIP: [&str; 8] = [
    "script", "style", "noscript", "svg", "nav", "footer", "header", "form",
];
const BLOCK: [&str; 11] = [
    "p", "div", "br", "li", "h1", "h2", "h3", "h4", "tr", "section", "article",
];

/// Decode character references: numeric ones and the common named ones.
fn unescape(text: &str) -> String {
    static REFERENCE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"&(#[0-9]{1,7}|#[xX][0-9a-fA-F]{1,6}|[a-zA-Z][a-zA-Z0-9]{1,31});?").unwrap()
    });
    REFERENCE
        .replace_all(text, |c: &regex::Captures| {
            let name = &c[1];
            let decoded =
                if let Some(hex) = name.strip_prefix("#x").or_else(|| name.strip_prefix("#X")) {
                    u32::from_str_radix(hex, 16).ok().and_then(char::from_u32)
                } else if let Some(dec) = name.strip_prefix('#') {
                    dec.parse().ok().and_then(char::from_u32)
                } else {
                    Some(match name {
                        "amp" => '&',
                        "lt" => '<',
                        "gt" => '>',
                        "quot" => '"',
                        "apos" => '\'',
                        "nbsp" => '\u{a0}',
                        "ndash" => '–',
                        "mdash" => '—',
                        "hellip" => '…',
                        "lsquo" => '‘',
                        "rsquo" => '’',
                        "ldquo" => '“',
                        "rdquo" => '”',
                        "copy" => '©',
                        "reg" => '®',
                        "trade" => '™',
                        "euro" => '€',
                        "pound" => '£',
                        "deg" => '°',
                        "middot" => '·',
                        "bull" => '•',
                        "times" => '×',
                        _ => return c[0].to_owned(),
                    })
                };
            decoded.map_or_else(|| "\u{fffd}".to_owned(), String::from)
        })
        .into_owned()
}

/// `(title, readable text)` of an HTML page.
pub(super) fn page_text(markup: &str) -> (String, String) {
    let lower = markup.to_ascii_lowercase();
    let (mut parts, mut title) = (String::new(), String::new());
    let (mut skipping, mut in_title) = (0usize, false);
    let mut at = 0;
    while at < markup.len() {
        let Some(offset) = markup[at..].find('<') else {
            break;
        };
        let data = &markup[at..at + offset];
        if in_title {
            title.push_str(&unescape(data));
        } else if skipping == 0 {
            parts.push_str(&unescape(data));
        }
        at += offset;
        if lower[at..].starts_with("<!--") {
            at = lower[at..].find("-->").map_or(markup.len(), |e| at + e + 3);
            continue;
        }
        let Some(end) = markup[at..].find('>') else {
            break;
        };
        let tag = &lower[at + 1..at + end];
        at += end + 1;
        if tag.starts_with('!') || tag.starts_with('?') {
            continue;
        }
        let closing = tag.starts_with('/');
        let name: String = tag
            .trim_start_matches('/')
            .chars()
            .take_while(|c| c.is_ascii_alphanumeric())
            .collect();
        let self_closing = tag.ends_with('/');
        if !closing && matches!(name.as_str(), "script" | "style") {
            // Raw text: everything up to the matching end tag is not markup.
            let end = format!("</{name}");
            at = lower[at..].find(&end).map_or(markup.len(), |e| at + e);
            if skipping == 0 && !self_closing {
                continue;
            }
        }
        if SKIP.contains(&name.as_str()) {
            if !closing && !self_closing {
                skipping += 1;
            } else if closing && skipping > 0 {
                skipping -= 1;
            }
        } else if name == "title" {
            in_title = !closing && !self_closing;
        } else if !closing && BLOCK.contains(&name.as_str()) {
            parts.push('\n');
        }
    }
    if at < markup.len() && skipping == 0 && !in_title {
        parts.push_str(&unescape(&markup[at..]));
    }
    static SPACES: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[ \t\r\x0c\x0b]+").unwrap());
    static GAPS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\n\s*\n+").unwrap());
    let text = SPACES.replace_all(&unescape(&parts), " ").into_owned();
    let text = GAPS.replace_all(&text, "\n\n").trim().to_owned();
    (title.trim().to_owned(), text)
}

/// Untrusted PDFs are only read under a memory limit. The reader on Windows sets
/// its own; on Linux that needs `prlimit`.
#[cfg(windows)]
async fn pdf_text(data: &[u8]) -> std::result::Result<String, String> {
    let text = crate::session::meaning::text::pdf_text(data, 400_000, 15)
        .await
        .map_err(|_| "Web page: choose a shorter PDF excerpt.")?
        .ok_or("Web page: PDF extraction failed. Check the PDF or choose a shorter excerpt.")?;
    Ok(String::from_utf8_lossy(&text).into_owned())
}
#[cfg(target_os = "linux")]
async fn pdf_text(data: &[u8]) -> std::result::Result<String, String> {
    if super::host::installed("pdftotext").then_some(()).is_none() {
        return Err("Install Poppler's pdftotext to attach PDFs.".into());
    }
    let Some(limiter) = ["/bin/prlimit", "/usr/bin/prlimit"]
        .into_iter()
        .find(|p| std::path::Path::new(p).is_file())
    else {
        return Err("Install util-linux prlimit to read PDFs with a memory limit.".into());
    };
    let pdftotext = super::super::platform::files::program("pdftotext").unwrap_or_default();
    let mut cmd = tokio::process::Command::new(limiter);
    cmd.args(["--as=536870912", "--cpu=12", "--"])
        .arg(pdftotext)
        .args(["-enc", "UTF-8", "-", "-"]);
    let out = process::run(&mut cmd, data, 400_000, 15)
        .await
        .map_err(|_| "Web page: choose a shorter PDF excerpt.".to_owned())?;
    if !out.success {
        return Err(
            "Web page: PDF extraction failed. Check the PDF or choose a shorter excerpt.".into(),
        );
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

async fn read_web_page(address: &str) -> Result<String> {
    let doc = public::get(
        address.trim(),
        &[("User-Agent", "Mozilla/5.0 (Happy Bot)")],
        MAX_DOWNLOAD_BYTES,
        20,
        true,
    )
    .await
    .map_err(|e| Fault::failed(format!("the page could not be fetched: {e}")))?;
    if doc.data.len() > MAX_DOWNLOAD_BYTES {
        return Err(Fault::failed("the page is too large to read here"));
    }
    let kind = doc.kind.as_str();
    let (title, text) = if kind == "application/pdf" || doc.data.starts_with(b"%PDF-") {
        (
            doc.url.clone(),
            pdf_text(&doc.data).await.map_err(Fault::failed)?,
        )
    } else if kind.starts_with("text/html") || kind == "application/xhtml+xml" {
        page_text(&String::from_utf8_lossy(&doc.data))
    } else if kind.starts_with("text/") || kind.ends_with("json") {
        (
            doc.url.clone(),
            String::from_utf8_lossy(&doc.data).into_owned(),
        )
    } else {
        return Err(Fault::failed(format!(
            "the address is a {kind} file, not a page that can be read as text"
        )));
    };
    let total = text.chars().count();
    let cut = if total <= MAX_PAGE_CHARS {
        String::new()
    } else {
        format!("\n[cut: {} more characters]", total - MAX_PAGE_CHARS)
    };
    let shown: String = text.chars().take(MAX_PAGE_CHARS).collect();
    Ok(format!("{title}\n{}\n\n{shown}{cut}", doc.url))
}

fn bookmarks(contains: &str) -> String {
    let words: Vec<String> = contains
        .to_lowercase()
        .split_whitespace()
        .map(String::from)
        .collect();
    let mut lines: Vec<String> = Vec::new();
    for (title, url, browser) in browsers::marked() {
        let hay = format!("{title} {url}").to_lowercase();
        if words.iter().all(|w| hay.contains(w)) {
            let line = format!(
                "{}  {url}  [{browser}]",
                if title.is_empty() { &url } else { &title }
            );
            if !lines.contains(&line) {
                lines.push(line);
                if lines.len() >= MAX_LISTED {
                    break;
                }
            }
        }
    }
    if lines.is_empty() {
        "No bookmark matches.".into()
    } else {
        lines.join("\n")
    }
}

pub(super) async fn run(name: &str, args: &Value) -> Result<String> {
    match name {
        "read_web_page" => read_web_page(args["url"].as_str().unwrap_or_default()).await,
        "browser_bookmarks" => {
            let contains = args["contains"].as_str().unwrap_or_default().to_owned();
            super::super::api::blocking(move || Ok(bookmarks(&contains))).await
        }
        _ => Err(Fault::invalid("That tool is unavailable.")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn html_becomes_title_and_readable_text() {
        let (title, text) = page_text(
            "<!DOCTYPE html><html><head><title>A &amp; B</title><style>p{x:1}</style>\
             <script>if (a<b) document.write('<p>x</p>')</script></head><body><nav>Menu</nav>\
             <h1>Heading</h1><p>One&nbsp;two   three &lt;tag&gt; &#x263A;</p><!-- hidden <p>no</p> -->\
             <div>Last<br>line</div><footer>Foot</footer></body></html>",
        );
        assert_eq!(title, "A & B");
        assert_eq!(text, "Heading\nOne\u{a0}two three <tag> ☺\nLast\nline");
    }
}
