//! A reply's Markdown as plain sentences for reading aloud, ported from the
//! reference `spoken_text.py`.
//!
//! `reader::Reader::start` passes every text it speaks through `speakable`, so
//! the Read aloud button and hands-free answers never read `**`, `-`, `#` or
//! whole web addresses aloud. Pure text in, text out: no state and no I/O.
//!
//! Fenced code becomes one sentence (`CODE_NOTE`). Headings, list items, quotes
//! and table rows lose their markers and end as sentences; table separators
//! and rules are dropped. Emphasis, inline code and HTML tags keep their text;
//! a link or picture reads as its text and a bare address as its site name.
//! Backslash escapes are undone and underscores inside words are kept.
//! Paragraphs are joined by blank lines, which both engines treat as pauses.
//!
//! The reference's emphasis patterns rely on look-around and backreferences,
//! which the `regex` crate lacks, so `delimited` and `single` scan for them by
//! hand with the same rules (the opening mark is followed, and the closing mark
//! preceded, by a non-space; a single `*` or `_` is not inside a word).
use regex::{Captures, Regex};
use std::sync::LazyLock;

pub(super) const CODE_NOTE: &str = "There is code on screen.";

macro_rules! pattern {
    ($name:ident, $re:expr) => {
        static $name: LazyLock<Regex> = LazyLock::new(|| Regex::new($re).unwrap());
    };
}
pattern!(FENCE, r"^\s*(`{3,}|~{3,})");
pattern!(RULE, r"^\s*(?:[-*_]\s*){3,}$");
pattern!(
    TABLE_SEPARATOR,
    r"^\s*\|?\s*:?-{2,}:?\s*(?:\|\s*:?-{2,}:?\s*)*\|?\s*$"
);
pattern!(HEADING, r"^\s{0,3}#{1,6}\s+(.*?)\s*#*\s*$");
pattern!(BULLET, r"^\s*(?:[-*+]|•)\s+(?:\[[ xX]\]\s+)?");
pattern!(NUMBERED, r"^\s*(\d+)[.)]\s+");
pattern!(QUOTE, r"^\s*(?:>\s?)+");
pattern!(IMAGE, r"!\[([^\]]*)\]\([^)]*\)");
pattern!(LINK, r"\[([^\]]+)\]\([^)]*\)");
pattern!(AUTOLINK, r"<(https?://[^>\s]+)>");
pattern!(URL, r#"\bhttps?://[^\s)\]>]*[^\s)\]>.,;:!?'"]"#);
pattern!(TAG, r"</?[A-Za-z][^>]*>");
pattern!(CODE, r"`+([^`]*)`+");
pattern!(ESCAPE, r"\\([\\`*_{}\[\]()#+\-.!|~>])");
pattern!(ESCAPED, "[\u{F0000}-\u{F007F}]");
pattern!(SPACES, r"[ \t]+");
pattern!(ENDS_SENTENCE, r#"[.!?:;…]['")\]]*$"#);

fn site(caps: &Captures) -> String {
    let host = url::Url::parse(&caps[0])
        .ok()
        .and_then(|u| u.host_str().map(|h| h.trim_matches(['[', ']']).to_owned()))
        .unwrap_or_default();
    let host = host.strip_prefix("www.").unwrap_or(&host);
    if host.is_empty() {
        "a link".into()
    } else {
        host.into()
    }
}
fn word(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}
/// `**text**`, `__text__` or `~~text~~` replaced by `text`.
fn delimited(text: &str, marks: &[&str]) -> String {
    let mut out = String::new();
    let mut rest = text;
    'scan: while let Some(c) = rest.chars().next() {
        for mark in marks {
            let Some(after) = rest.strip_prefix(mark) else {
                continue;
            };
            if after.chars().next().is_none_or(char::is_whitespace) {
                continue;
            }
            let first = after.chars().next().unwrap().len_utf8();
            for (at, _) in after.match_indices(mark).filter(|(at, _)| *at >= first) {
                let inner = &after[..at];
                if inner.contains('\n') {
                    break;
                }
                if inner
                    .chars()
                    .next_back()
                    .is_some_and(|c| !c.is_whitespace())
                {
                    out.push_str(inner);
                    rest = &after[at + mark.len()..];
                    continue 'scan;
                }
            }
        }
        out.push(c);
        rest = &rest[c.len_utf8()..];
    }
    out
}
/// `*text*` or `_text_` outside words replaced by `text`.
fn single(text: &str, mark: char) -> String {
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::new();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        let before_ok = i == 0 || !(word(chars[i - 1]) || chars[i - 1] == mark);
        if c == mark && before_ok && chars.get(i + 1).is_some_and(|n| !n.is_whitespace()) {
            let close = (i + 1..chars.len()).find(|&j| chars[j] == mark || chars[j] == '\n');
            if let Some(j) = close.filter(|&j| chars[j] == mark && j > i + 1)
                && !chars[j - 1].is_whitespace()
                && !chars.get(j + 1).is_some_and(|&n| word(n) || n == mark)
            {
                out.extend(&chars[i + 1..j]);
                i = j + 1;
                continue;
            }
        }
        out.push(c);
        i += 1;
    }
    out
}
fn inline(text: &str) -> String {
    // An escaped mark is a literal character: hide it from the patterns below,
    // then put it back.
    let text = ESCAPE.replace_all(text, |c: &Captures| {
        char::from_u32(0xF0000 + c[1].chars().next().unwrap() as u32)
            .unwrap()
            .to_string()
    });
    let text = IMAGE.replace_all(&text, "$1");
    let text = LINK.replace_all(&text, "$1");
    let text = AUTOLINK.replace_all(&text, "$1");
    let text = URL.replace_all(&text, site);
    let text = TAG.replace_all(&text, "");
    let text = CODE.replace_all(&text, "$1");
    let text = delimited(&text, &["**", "__"]);
    let text = delimited(&text, &["~~"]);
    let text = single(&text, '*');
    let text = single(&text, '_');
    let text = ESCAPED.replace_all(&text, |c: &Captures| {
        char::from_u32(c[0].chars().next().unwrap() as u32 - 0xF0000)
            .unwrap()
            .to_string()
    });
    SPACES.replace_all(&text, " ").trim().to_owned()
}
fn sentence(text: String) -> String {
    if text.is_empty() || ENDS_SENTENCE.is_match(&text) {
        text
    } else {
        text + "."
    }
}
/// The text of `markdown` as it should be spoken; see the module header.
pub(super) fn speakable(markdown: &str) -> String {
    let mut paragraphs: Vec<Vec<String>> = vec![vec![]];
    let mut fence = String::new();
    for line in markdown.replace("\r\n", "\n").split('\n') {
        let opening = FENCE.captures(line);
        if !fence.is_empty() {
            if opening.is_some() && line.trim().starts_with(fence.as_str()) {
                fence.clear();
            }
            continue;
        }
        if let Some(open) = opening {
            fence = open[1].to_owned();
            paragraphs.push(vec![CODE_NOTE.into()]);
            paragraphs.push(vec![]);
            continue;
        }
        if line.trim().is_empty() {
            paragraphs.push(vec![]);
            continue;
        }
        if RULE.is_match(line) || TABLE_SEPARATOR.is_match(line) {
            continue;
        }
        if let Some(heading) = HEADING.captures(line) {
            paragraphs.push(vec![sentence(inline(&heading[1]))]);
            paragraphs.push(vec![]);
            continue;
        }
        let line = QUOTE.replace(line, "");
        let last = paragraphs.last_mut().unwrap();
        if line.trim().starts_with('|') || line.matches('|').count() >= 2 {
            let cells: Vec<String> = line
                .trim()
                .trim_matches('|')
                .split('|')
                .map(inline)
                .filter(|c| !c.is_empty())
                .collect();
            last.push(sentence(cells.join(", ")));
        } else if let Some(n) = NUMBERED.captures(&line) {
            let end = n.get(0).unwrap().end();
            last.push(sentence(format!("{}. {}", &n[1], inline(&line[end..]))));
        } else if let Some(b) = BULLET.find(&line) {
            last.push(sentence(inline(&line[b.end()..])));
        } else {
            last.push(inline(&line));
        }
    }
    paragraphs
        .iter()
        .map(|p| {
            p.iter()
                .filter(|s| !s.is_empty())
                .cloned()
                .collect::<Vec<_>>()
                .join(" ")
        })
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join("\n\n")
}

#[cfg(test)]
mod tests {
    use super::*;
    // The reference's tests/test_spoken_text.py cases, verbatim.
    #[test]
    fn reply_reads_naturally() {
        let reply = "## When fall happens in New Zealand\nBecause New Zealand is in the **Southern Hemisphere**, its seasons are *reversed*.\n\n## What the season is like\n- **The transition season:** Autumn is the bridge from summer to winter\n- Wine harvest runs through `March` and April\n\nSee [the Wikipedia article](https://en.wikipedia.org/wiki/Autumn) or https://www.metservice.com/national.";
        assert_eq!(
            speakable(reply),
            "When fall happens in New Zealand.\n\nBecause New Zealand is in the Southern Hemisphere, its seasons are reversed.\n\nWhat the season is like.\n\nThe transition season: Autumn is the bridge from summer to winter. Wine harvest runs through March and April.\n\nSee the Wikipedia article or metservice.com."
        );
    }
    #[test]
    fn numbered_steps_keep_their_numbers() {
        assert_eq!(
            speakable("Do this:\n1. Open **Settings**\n2) Choose _Display_."),
            "Do this: 1. Open Settings. 2. Choose Display."
        );
    }
    #[test]
    fn code_is_announced() {
        assert_eq!(
            speakable("Run this:\n```bash\nsudo pacman -Syu --noconfirm\n```\nThen restart."),
            format!("Run this:\n\n{CODE_NOTE}\n\nThen restart.")
        );
        assert_eq!(
            speakable("Start:\n~~~\nunterminated *code"),
            format!("Start:\n\n{CODE_NOTE}")
        );
    }
    #[test]
    fn tables_quotes_and_rules() {
        assert_eq!(
            speakable(
                "| Drive | Free |\n|---|---:|\n| `/` | 40 GB |\n\n---\n> **Note:** back up first"
            ),
            "Drive, Free. /, 40 GB.\n\nNote: back up first"
        );
    }
    #[test]
    fn words_and_symbols_that_are_not_markup_stay() {
        assert_eq!(
            speakable("Edit my_config_file and 2 * 3 = 6, not \\*bold\\*."),
            "Edit my_config_file and 2 * 3 = 6, not *bold*."
        );
        assert_eq!(
            speakable("Checked ~~old~~ new <b>value</b> ✓"),
            "Checked old new value ✓"
        );
        assert_eq!(speakable("- **Bold** item"), "Bold item.");
        assert_eq!(speakable("a ** b ** c"), "a ** b ** c");
        assert_eq!(speakable("<https://www.example.org/x>"), "example.org");
    }
}
