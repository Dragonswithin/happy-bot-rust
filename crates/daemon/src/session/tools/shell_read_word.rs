//! Build one word of a shell command line while `shell_read_line` reads it,
//! noting what bash may still make of it.
//!
//! Port of `_Draft` and `_pattern_at` of Happy Bot KDE `shell_reads.py`. A
//! [`Draft`] collects the word's literal text (quoted or not) and its expansions
//! (a NUL character in the text, for a substitution or a variable) and, when the
//! word ends, gives the `shell_read_options::Word` with its flags: whether it may
//! become several words or none (unquoted substitution, untrusted variable,
//! brace expansion), begin with "-" (an expansion or a file-name pattern at its
//! start), vanish (nothing but unquoted variables), or match several files.
//! Invariant: `bare` has exactly one character for each character of the text,
//! "\x01" for every one that was quoted or put in, so patterns and braces are
//! looked for only where bash would see them. Pure, no I/O.

use super::shell_read_options::Word;
use regex::Regex;
use std::sync::LazyLock;

/// Python's `str.isdigit()`: decimal digits and the other digits Unicode 16
/// gives a digit value (superscripts, subscripts, circled digits and the like).
static DIGITS: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(concat!(
        r"\A[\p{Nd}\x{b2}\x{b3}\x{b9}\x{1369}-\x{1371}\x{19da}\x{2070}\x{2074}-\x{2079}",
        r"\x{2080}-\x{2089}\x{2460}-\x{2468}\x{2474}-\x{247c}\x{2488}-\x{2490}\x{24ea}",
        r"\x{24f5}-\x{24fd}\x{24ff}\x{2776}-\x{277e}\x{2780}-\x{2788}\x{278a}-\x{2792}",
        r"\x{10a40}-\x{10a43}\x{10e60}-\x{10e68}\x{11052}-\x{1105a}\x{1f100}-\x{1f10a}]+\z",
    ))
    .expect("digits")
});

/// The first `wanted` in `chars` from `from` on.
pub(super) fn find(chars: &[char], wanted: char, from: usize) -> Option<usize> {
    let found = chars.iter().skip(from).position(|&c| c == wanted);
    found.map(|at| at + from)
}

/// Whether a file-name pattern ("*", "?" or "[...]") starts at `bare[at]`, or
/// with `anywhere` stands somewhere from there on. A "[" never closed is itself.
fn pattern_at(bare: &[char], at: usize, anywhere: bool) -> bool {
    if anywhere {
        let rest = bare.get(at..).unwrap_or_default();
        return rest.contains(&'*')
            || rest.contains(&'?')
            || find(bare, '[', at).is_some_and(|open| find(bare, ']', open + 2).is_some());
    }
    matches!(bare.get(at), Some('*' | '?'))
        || (bare.get(at) == Some(&'[') && find(bare, ']', at + 2).is_some())
}

/// A word while it is being read: its text so far and what bash may still make of it.
#[derive(Default)]
pub(super) struct Draft {
    pub(super) text: String,
    /// The same, with "\x01" for every character that was quoted or put in.
    pub(super) bare: Vec<char>,
    expands: bool,
    split: bool,
    option: bool,
    several: bool,
    solid: bool,
    /// Nothing but possibly empty parts so far.
    lead: bool,
    /// Nothing but bare digits so far.
    pub(super) digits: bool,
    /// Where in `bare` the first written character stands, if it is not quoted.
    start: Option<usize>,
}

impl Draft {
    pub(super) fn new() -> Self {
        let (lead, digits) = (true, true);
        Self {
            lead,
            digits,
            ..Self::default()
        }
    }
    pub(super) fn literal(&mut self, text: &str, quoted: bool) {
        if text.is_empty() {
            return;
        }
        if self.lead && self.expands && text.starts_with('-') {
            self.option = true; // "$unset-o" is "-o"
        }
        if self.lead && !quoted {
            self.start = Some(self.bare.len());
        }
        self.lead = false;
        self.digits = self.digits && !quoted && DIGITS.is_match(text);
        self.solid = true;
        self.text.push_str(text);
        if quoted {
            self.bare.extend(text.chars().map(|_| '\x01'));
        } else {
            self.bare.extend(text.chars());
        }
    }
    /// Quotes were opened: the word exists even if nothing is in them.
    pub(super) fn quotes(&mut self) {
        self.solid = true;
        self.digits = false;
    }
    /// Bash puts something here: anything at all (`wild`), or the value of a session variable.
    pub(super) fn expansion(&mut self, wild: bool, quoted: bool) {
        self.text.push('\0');
        self.bare.push('\x01');
        self.expands = true;
        self.digits = false;
        if wild {
            self.option = self.option || self.lead;
            self.split = self.split || !quoted;
        } else if !quoted {
            self.several = true;
        }
        self.solid = self.solid || quoted;
    }
    pub(super) fn word(self) -> Word {
        let bare = &self.bare;
        let pattern = pattern_at(bare, 0, true);
        // "{a,b}" and "{1..3}" become several words; "@{upstream}" and "{}" stay as they are.
        let brace = find(bare, '{', 0).is_some_and(|open| {
            let dots = (open..bare.len().saturating_sub(1))
                .find(|&at| bare[at] == '.' && bare[at + 1] == '.');
            [find(bare, ',', open), dots]
                .into_iter()
                .flatten()
                .min()
                .is_some_and(|parts| find(bare, '}', parts).is_some())
        });
        Word {
            pattern,
            several: self.several || pattern,
            // "*.txt" may match a file called "-o"; "./*.txt" cannot.
            option: self.option
                || self
                    .start
                    .is_some_and(|start| pattern_at(bare, start, false)),
            split: self.split || brace,
            vanish: self.expands && !self.solid,
            expands: self.expands,
            text: self.text,
        }
    }
}
