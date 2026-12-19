//! An archive page's HTML as light Markdown for Happy Bot's own text view, and
//! search snippets made plain. Port of the reference `offline_reader.py`
//! `ArticleCleaner`, `_link_target` and `_plain`.
//!
//! `clean` keeps headings, paragraphs, lists, bold, italic and links, and
//! drops what reads badly as text: scripts, tables (infoboxes), figures,
//! navigation boxes, reference marks and lists, edit links and pronunciation
//! buttons (`SKIP_TAGS`, `SKIP_CLASSES`, `role="note"`), and the `h1` the view
//! shows itself. A class is skipped when it equals a listed name or starts with
//! it and `-`, so `vector-toc-available` on `body` never hides the page. A link
//! to another page keeps that page's archive path as its target and web links
//! keep their address; anything else is plain text. Pages longer than
//! `MAX_ARTICLE_CHARS` are cut at a paragraph and marked as cut.
//!
//! Pages are read through `html::tokens`. As with Python's `HTMLParser`, an
//! end tag closes anything left open inside it, and a self-closing tag both
//! opens and closes. Pure functions; no I/O.
use super::html::{Token, tokens, unescape};
use regex::Regex;
use std::sync::LazyLock;

pub(super) const MAX_ARTICLE_CHARS: usize = 120_000;
const SKIP_TAGS: &[&str] = &[
    "script", "style", "table", "figure", "audio", "video", "math", "noscript", "link", "meta",
    "title",
];
const SKIP_CLASSES: &[&str] = &[
    "infobox",
    "navbox",
    "sidebar",
    "metadata",
    "mw-editsection",
    "reference",
    "references",
    "reflist",
    "mw-references",
    "noprint",
    "thumb",
    "hatnote",
    "ext-phonos",
    "shortdescription",
    "navigation-not-searchable",
    "toc",
    "gallery",
    "mw-empty-elt",
    "mbox",
    "ambox",
    "portal",
    "catlinks",
    "mw-normal-catlinks",
    "mw-hidden-catlinks",
];
const VOID_TAGS: &[&str] = &[
    "br", "img", "hr", "wbr", "input", "meta", "link", "source", "col", "area", "base", "embed",
    "track",
];
fn heading(tag: &str) -> Option<&'static str> {
    match tag {
        "h2" => Some("## "),
        "h3" => Some("### "),
        "h4" | "h5" | "h6" => Some("#### "),
        _ => None,
    }
}

#[derive(Default)]
struct Cleaner {
    out: String,
    skip_depth: usize,
    stack: Vec<String>,
    link: Vec<String>,
    in_body: bool,
}
impl Cleaner {
    fn skipped(tag: &str, attrs: &[(String, String)]) -> bool {
        let get = |k: &str| {
            attrs
                .iter()
                .find(|(n, _)| n == k)
                .map_or("", |(_, v)| v.as_str())
        };
        SKIP_TAGS.contains(&tag)
            || get("role") == "note"
            || get("class").split_whitespace().any(|token| {
                SKIP_CLASSES.iter().any(|name| {
                    token == *name || token.strip_prefix(name).is_some_and(|r| r.starts_with('-'))
                })
            })
    }
    fn start(&mut self, tag: &str, attrs: &[(String, String)]) {
        if tag == "body" {
            self.in_body = true;
        }
        if VOID_TAGS.contains(&tag) {
            if tag == "br" && self.skip_depth == 0 {
                self.out.push('\n');
            }
            return;
        }
        self.stack.push(tag.to_owned());
        if self.skip_depth > 0 || Self::skipped(tag, attrs) || tag == "h1" {
            self.skip_depth += 1;
            return;
        }
        match tag {
            t if heading(t).is_some() => {
                self.out.push_str("\n\n");
                self.out.push_str(heading(t).unwrap())
            }
            "p" | "div" | "section" | "blockquote" | "dl" => self.out.push_str("\n\n"),
            "li" => self.out.push_str("\n- "),
            "dt" => self.out.push_str("\n\n**"),
            "b" | "strong" => self.out.push_str("**"),
            "i" | "em" => self.out.push('*'),
            "a" => {
                let href = attrs
                    .iter()
                    .find(|(n, _)| n == "href")
                    .map_or("", |(_, v)| v.as_str());
                let target = link_target(href);
                if !target.is_empty() {
                    self.out.push('[');
                }
                self.link.push(target);
            }
            _ => {}
        }
    }
    fn end(&mut self, tag: &str) {
        if VOID_TAGS.contains(&tag) || !self.stack.iter().any(|t| t == tag) {
            return;
        }
        while let Some(open) = self.stack.pop() {
            if self.skip_depth > 0 {
                self.skip_depth -= 1;
            } else {
                self.close(&open);
            }
            if open == tag {
                return;
            }
        }
    }
    fn close(&mut self, tag: &str) {
        match tag {
            "b" | "strong" | "dt" => self.out.push_str("**"),
            "i" | "em" => self.out.push('*'),
            "a" => {
                if let Some(target) = self.link.pop()
                    && !target.is_empty()
                {
                    self.out.push_str(&format!("]({target})"));
                }
            }
            t if heading(t).is_some() || matches!(t, "p" | "ul" | "ol" | "dl") => {
                self.out.push('\n')
            }
            _ => {}
        }
    }
    fn text(&mut self, data: &str) {
        if self.skip_depth > 0 || !self.in_body {
            return;
        }
        let mut text = String::with_capacity(data.len());
        let mut space = false;
        for c in unescape(data).chars() {
            if c.is_whitespace() {
                space = true;
            } else {
                if space {
                    text.push(' ');
                    space = false;
                }
                text.push(c);
            }
        }
        if space {
            text.push(' ');
        }
        if self.link.last().is_some_and(|t| !t.is_empty()) {
            text = text.replace('[', "(").replace(']', ")");
        }
        self.out.push_str(&text);
    }
}

static EMPTY_LINKS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\[\s*\]\([^)]*\)").unwrap());
static TRAILING: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[ \t]+\n").unwrap());
static EMPTY_ITEMS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?m)^- *$\n?").unwrap());
static GAPS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\n{3,}").unwrap());
static EMPTY_HEADINGS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?m)^#{2,4} *\n").unwrap());

/// `(markdown, cut)` for a page's HTML (see the module docs).
pub(super) fn clean(html: &str) -> (String, bool) {
    clean_within(html, MAX_ARTICLE_CHARS)
}
fn clean_within(html: &str, limit: usize) -> (String, bool) {
    let mut cleaner = Cleaner::default();
    for token in tokens(html) {
        match token {
            Token::Start(tag, attrs, closed) => {
                cleaner.start(&tag, &attrs);
                if closed {
                    cleaner.end(&tag)
                }
            }
            Token::End(tag) => cleaner.end(&tag),
            Token::Text(text) => cleaner.text(text),
        }
    }
    let text = EMPTY_LINKS.replace_all(&cleaner.out, "");
    let text = TRAILING.replace_all(&text, "\n");
    let text = EMPTY_ITEMS.replace_all(&text, "");
    let text = GAPS.replace_all(&text, "\n\n");
    let text = EMPTY_HEADINGS.replace_all(&text, "");
    let text = text.trim();
    let Some((limit_at, _)) = text.char_indices().nth(limit) else {
        return (text.to_owned(), false);
    };
    let cut = text[..limit_at]
        .rfind("\n\n")
        .filter(|&c| c > 0)
        .unwrap_or(limit_at);
    (text[..cut].trim_end().to_owned(), true)
}

/// Another page's archive path, a web address, or "" for a link shown as
/// plain text (notes, anchors, other schemes, site-absolute paths).
pub(super) fn link_target(href: &str) -> String {
    if href.is_empty() || href.starts_with('#') {
        return String::new();
    }
    if href.starts_with("http://") || href.starts_with("https://") {
        return href.to_owned();
    }
    if href.split('/').next().unwrap_or("").contains(':') || href.starts_with('/') {
        return String::new();
    }
    let path = href.strip_prefix("./").unwrap_or(href);
    let path = path
        .split('#')
        .next()
        .unwrap_or("")
        .split('?')
        .next()
        .unwrap_or("");
    path.replace(')', "%29")
        .replace('(', "%28")
        .replace(' ', "_")
}

static MARKDOWN_LINK: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\[([^\]]*)\]\([^)]*\)").unwrap());
fn word(c: Option<char>) -> bool {
    c.is_some_and(|c| c.is_alphanumeric() || c == '_')
}
/// `_text_` emphasis removed where the underscores are not inside a word.
fn without_emphasis(text: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::with_capacity(text.len());
    let mut i = 0;
    while i < chars.len() {
        if chars[i] == '_'
            && !word(i.checked_sub(1).map(|p| chars[p]))
            && let Some(len) = chars[i + 1..].iter().position(|&c| c == '_')
            && len > 0
            && !word(chars.get(i + len + 2).copied())
        {
            out.extend(&chars[i + 1..i + 1 + len]);
            i += len + 2;
            continue;
        }
        out.push(chars[i]);
        i += 1;
    }
    out
}
/// Heading marks of one to six `#` at the start or after white space, with the
/// white space after them, removed.
fn without_headings(text: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::with_capacity(text.len());
    let mut i = 0;
    while i < chars.len() {
        if chars[i] == '#' && (i == 0 || chars[i - 1].is_whitespace()) {
            let run = chars[i..].iter().take_while(|&&c| c == '#').count();
            if run <= 6 && chars.get(i + run).is_some_and(|c| c.is_whitespace()) {
                i += run;
                while chars.get(i).is_some_and(|c| c.is_whitespace()) {
                    i += 1;
                }
                continue;
            }
        }
        out.push(chars[i]);
        i += 1;
    }
    out
}
/// A search snippet without Markdown, at most 200 characters; a manual page's
/// COLOPHON says nothing about the page and becomes "".
pub(super) fn plain(snippet: &str) -> String {
    let text = MARKDOWN_LINK.replace_all(snippet, "$1").replace("**", "");
    let text = without_headings(&without_emphasis(&text));
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if text.starts_with("COLOPHON ") {
        return String::new();
    }
    text.chars().take(200).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const ARTICLE: &str = r##"<html><head><title>T</title><style>p{}</style></head><body class="vector-toc-available">
<h1>Eiffel Tower</h1><section><div class="hatnote">For other uses see X.</div>
<table class="infobox"><tr><td>Height 330 m</td></tr></table>
<p>The <b>Eiffel Tower</b> is a <a rel="mw:WikiLink" href="Lattice_tower">lattice tower</a> in
<a href="./Paris">Paris</a>.<sup class="reference"><a href="#cite_note-1">[1]</a></sup> It is <i>tall</i>.</p>
<h2>History</h2><ul><li>Built <a href="https://example.org/x">1889</a></li><li></li></ul>
<div class="navbox"><a href="Other">navigation</a></div>
<div class="catlinks">Categories: Towers</div></section></body></html>"##;

    #[test]
    fn articles_become_clean_light_markdown() {
        let (text, cut) = clean(ARTICLE);
        assert!(!cut);
        assert_eq!(
            text,
            "The **Eiffel Tower** is a [lattice tower](Lattice_tower) in [Paris](Paris). It is *tall*.\n\n## History\n\n- Built [1889](https://example.org/x)"
        );
        assert!(clean_within(ARTICLE, 40).1);
        let (short, _) = clean_within(ARTICLE, 40);
        assert!(short.chars().count() <= 40);
    }

    #[test]
    fn references_and_odd_markup_are_read_like_a_browser() {
        let (text, _) = clean(
            "<body><p>Fish &amp; chips&nbsp;&#8211; &#x263A; &bogus; a<b>c<br/>d</p><p>1 < 2 <!-- x --></p><script>if (a<b) {}</script></body>",
        );
        assert_eq!(text, "Fish & chips – ☺ &bogus; a**c\nd**\n\n1 < 2");
        assert_eq!(clean("<div class=infobox>gone</div><body>kept").0, "kept");
    }

    #[test]
    fn link_targets_keep_articles_and_web_addresses_only() {
        for (href, target) in [
            ("Paris", "Paris"),
            ("./Windsor%2C_Ontario#History", "Windsor%2C_Ontario"),
            ("#cite_note-1", ""),
            ("https://example.org", "https://example.org"),
            ("Category%3AX", "Category%3AX"),
            ("/w/x", ""),
            ("geo:42,-83", ""),
            ("Python_(language)", "Python_%28language%29"),
        ] {
            assert_eq!(link_target(href), target, "{href}");
        }
    }

    #[test]
    fn snippets_lose_heading_marks_emphasis_and_a_man_pages_colophon() {
        assert_eq!(
            plain("## Name git-rebase - Reapply commits ## Description If"),
            "Name git-rebase - Reapply commits Description If"
        );
        assert_eq!(
            plain("## COLOPHON This page is part of the git project."),
            ""
        );
        assert_eq!(plain("C# and F#  are languages"), "C# and F# are languages");
        assert_eq!(
            plain("**Python** is a [language](Language)"),
            "Python is a language"
        );
        assert_eq!(
            plain("an _emphasis_ but snake_case_name"),
            "an emphasis but snake_case_name"
        );
    }
}
