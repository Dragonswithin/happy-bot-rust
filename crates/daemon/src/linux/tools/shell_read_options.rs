//! The words of a shell command and the options among them, for the rules that
//! tell which commands only read (`shell_reads`).
//!
//! Port of Happy Bot KDE `shell_read_options.py`. [`Word`] is one word of a
//! command as `shell_reads` read it from the line: its text with quotes removed
//! and a NUL character wherever bash will put in something only known when the
//! command runs. Its flags say what that can still do to the command:
//!
//! - `split`: the word may become several words, or none (an unquoted command
//!   substitution, an unquoted variable that is not trusted, a brace expansion);
//! - `option`: the word may begin with "-" when the command runs though it does
//!   not here (it begins with such a substitution, with an empty variable before
//!   a "-", or with a file-name pattern);
//! - `vanish`: the word may disappear (nothing but unquoted variables), so the
//!   words after it move up;
//! - `several`: the word may become several file names in ordinary use (an
//!   unquoted variable or pattern);
//! - `pattern`: the word holds an unquoted file-name pattern, which becomes as
//!   many words as files match.
//!
//! A program's reading form is written as a short description of its options
//! ([`spec`]) and a command's words are read against it by [`parse`], the way
//! getopt does: options and operands in any order, letters in one word, a value
//! attached or in the next word. [`leading`] does the same for programs that
//! stop at their first operand (awk, or git before its subcommand). Both answer
//! `None`, "not a read", for an option the description does not name (an
//! abbreviated one included), for a `split` word anywhere, for an `option` word
//! where an option could stand, and for a value that may be missing or become
//! several words when the command runs ([`value_at`]), because then the words
//! after it would be read differently.
//!
//! Invariant: a description must never give an option more appetite than the
//! program has, since an option described as taking the next word when the
//! program does not would hide that word from the rule. Where a program's habit
//! is not certain the description uses the forms that never take the next word
//! ("?" and "=="). [`only`] and [`first`] build a program's [`Rule`] from a
//! description; `shell_read_forms` holds the rules. Pure functions, no I/O.

use regex::Regex;
use std::{
    collections::{HashMap, HashSet},
    ops::Deref,
    sync::LazyLock,
};

/// A word of a command, with what bash may still make of it (see the header).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Word {
    pub(super) text: String,
    /// Holds text only known when the command runs, shown as "\0".
    pub(super) expands: bool,
    pub(super) split: bool,
    pub(super) option: bool,
    pub(super) vanish: bool,
    pub(super) several: bool,
    pub(super) pattern: bool,
}

impl Word {
    pub(super) fn new(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            ..Self::default()
        }
    }
    /// The word may turn into an option or into several words.
    pub(super) fn loose(&self) -> bool {
        self.split || self.option
    }
    /// The command gets exactly this text.
    pub(super) fn fixed(&self) -> bool {
        !(self.expands || self.split || self.several)
    }
    /// Whether the text is one of `names`.
    pub(super) fn is(&self, names: &[&str]) -> bool {
        names.contains(&self.text.as_str())
    }
}

impl Deref for Word {
    type Target = str;
    fn deref(&self) -> &str {
        &self.text
    }
}

impl PartialEq<&str> for Word {
    fn eq(&self, other: &&str) -> bool {
        self.text == *other
    }
}

/// How an option takes its value.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Takes {
    /// A flag: no value ("abc", "--name").
    Nothing,
    /// A value attached or in the next word ("k:", "--name=").
    Next,
    /// Maybe a value attached, never the next word ("u?", "--name?").
    Attached,
    /// A value attached with "=" only ("--name==").
    Joined,
    /// The next word when there is one ("--name+").
    NextIfAny,
}

/// Option name -> how it takes a value.
pub(super) type Options = HashMap<String, Takes>;
/// The options a command used, each with the values it was given.
pub(super) type Seen = HashMap<String, Vec<Word>>;
/// A rule: handed the words after a program's name, it says whether they only read.
pub(super) type Rule = Box<dyn Fn(&[Word]) -> bool + Send + Sync>;

static NUMBER: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\A-\d+\z").expect("number"));

/// Python's `\w` (`str.isalnum()` or "_"), which in Unicode 16 is exactly a
/// letter, a number or "_". The reference's patterns use it; Rust's `\w` also
/// takes marks and leaves out some numbers, so the rules spell this class out.
pub(super) const WORD: &str = r"[\p{L}\p{N}_]";
static WORD_CHAR: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(&format!(r"\A{WORD}\z")).expect("word"));

/// Python's `\w` for one character.
pub(super) fn word_char(c: char) -> bool {
    WORD_CHAR.is_match(c.encode_utf8(&mut [0; 4]))
}

/// A rule's options from its description.
///
/// "abc" is three one-letter flags. A name ending in ":" or "=" takes a value,
/// attached or in the next word; in "?" it may have a value attached and never
/// takes the next word; in "==" it must have its value attached with "="; in "+"
/// it takes the next word when there is one. "--[no-]name" stands for both
/// spellings, and "#" for a number given as an option ("-5").
pub(super) fn spec(text: &str) -> Options {
    let mut options = Options::new();
    for token in text.split_whitespace() {
        let (name, takes) = if let Some(name) = token.strip_suffix("==") {
            (name, Takes::Joined)
        } else {
            let cut = &token[..token.len() - 1];
            match token.chars().last() {
                Some('=' | ':') => (cut, Takes::Next),
                Some('?') => (cut, Takes::Attached),
                Some('+') => (cut, Takes::NextIfAny),
                _ => (token, Takes::Nothing),
            }
        };
        if let Some(rest) = name.strip_prefix("--[no-]") {
            options.insert(format!("--{rest}"), takes);
            options.insert(format!("--no-{rest}"), takes);
        } else if name.starts_with("--") {
            options.insert(name.to_owned(), takes);
        } else if takes != Takes::Nothing {
            options.insert(format!("-{name}"), takes);
        } else {
            options.extend(name.chars().map(|c| (format!("-{c}"), Takes::Nothing)));
        }
    }
    options
}

/// Several descriptions in one, later ones overriding earlier ones.
pub(super) fn merged(parts: &[&Options]) -> Options {
    parts.iter().flat_map(|part| (*part).clone()).collect()
}

/// Whether the word at `at` can be the value of the option before it: it is
/// there and stays exactly one word. If it could vanish, or match several files,
/// the words after it would move to other places.
pub(super) fn value_at(arguments: &[Word], at: usize) -> bool {
    arguments
        .get(at)
        .is_some_and(|word| !(word.split || word.vanish || word.pattern))
}

/// The options a command uses, each with the values it was given, and its operands.
///
/// `None` when the command is not in the form `options` describes (see the header).
pub(super) fn parse(arguments: &[Word], options: &Options) -> Option<(Seen, Vec<Word>)> {
    let mut seen = Seen::new();
    let mut operands = vec![];
    let mut at = 0;
    while at < arguments.len() {
        let word = &arguments[at];
        at += 1;
        if word.split {
            return None;
        }
        if *word == "--" && word.fixed() {
            // Every word after it is an operand, whatever it begins with.
            if arguments[at..].iter().any(|rest| rest.split) {
                return None;
            }
            operands.extend_from_slice(&arguments[at..]);
            return Some((seen, operands));
        }
        if word.option {
            return None;
        }
        if *word == "-" || !word.starts_with('-') {
            operands.push(word.clone());
        } else if options.contains_key("-#") && NUMBER.is_match(word) {
            let number = Word::new(&word[1..]);
            seen.entry("-#".into()).or_default().push(number);
        } else if word.starts_with("--") {
            let (name, joined) = match word.split_once('=') {
                Some((name, value)) => (name, Some(value)),
                None => (&word[..], None),
            };
            let takes = *options.get(name)?;
            if (joined.is_some() && takes == Takes::Nothing)
                || (takes == Takes::Joined && joined.is_none())
            {
                return None;
            }
            let value = match joined {
                Some(value) => Word::new(value),
                None if takes == Takes::Next
                    || (takes == Takes::NextIfAny && at < arguments.len()) =>
                {
                    if !value_at(arguments, at) {
                        return None;
                    }
                    at += 1;
                    arguments[at - 1].clone()
                }
                None => Word::default(),
            };
            seen.entry(name.to_owned()).or_default().push(value);
        } else {
            let mut letters = &word[1..];
            while let Some(letter) = letters.chars().next() {
                letters = &letters[letter.len_utf8()..];
                let name = format!("-{letter}");
                let takes = *options.get(&name)?;
                let mut value = Word::default();
                if takes == Takes::Next && letters.is_empty() {
                    if !value_at(arguments, at) {
                        return None;
                    }
                    value = arguments[at].clone();
                    at += 1;
                } else if matches!(takes, Takes::Next | Takes::Attached) {
                    if takes == Takes::Next && letters.trim_matches('\0').is_empty() {
                        // The attached value may be empty: the option would take the next word.
                        return None;
                    }
                    value = Word::new(letters);
                    letters = "";
                }
                seen.entry(name).or_default().push(value);
            }
        }
    }
    Some((seen, operands))
}

/// A rule: only these options, at most `operands` operands (each surely one
/// word), and one of `needs` among the options.
pub(super) fn only(
    options: Options,
    operands: Option<usize>,
    needs: &'static [&'static str],
) -> Rule {
    Box::new(move |arguments| {
        let Some((seen, found)) = parse(arguments, &options) else {
            return false;
        };
        if !needs.is_empty() && !needs.iter().any(|name| seen.contains_key(*name)) {
            return false;
        }
        operands.is_none_or(|most| found.len() <= most && !found.iter().any(|word| word.several))
    })
}

/// The options in front of a command's first operand, and the words from that
/// operand on, for a program that stops looking for options there. `None` when
/// an option is not in `options` or a word in front of the operand, or the
/// operand itself, could be something else when the command runs.
pub(super) fn leading(arguments: &[Word], options: &Options) -> Option<(Seen, Vec<Word>)> {
    let mut seen = Seen::new();
    let mut at = 0;
    while at < arguments.len() {
        let word = &arguments[at];
        if word.loose() || word.vanish {
            return None;
        }
        if *word == "--" && word.fixed() {
            return Some((seen, arguments[at + 1..].to_vec()));
        }
        if *word == "-" || !word.starts_with('-') {
            return Some((seen, arguments[at..].to_vec()));
        }
        let found = match parse(&arguments[at..at + 1], options) {
            Some(found) => found,
            None => {
                let end = arguments.len().min(at + 2);
                let found = parse(&arguments[at..end], options)?;
                if !found.1.is_empty() {
                    return None;
                }
                at += 1; // the option took the next word as its value
                found
            }
        };
        for (name, values) in found.0 {
            seen.entry(name).or_default().extend(values);
        }
        at += 1;
    }
    Some((seen, vec![]))
}

/// A rule for a program whose first operand says what it does: that word must be
/// one of `reads`, and the options before and after it must be in `text`.
/// `none`: with no such word it also reads.
pub(super) fn first(reads: &'static str, text: &str, none: bool) -> Rule {
    let names: HashSet<&str> = reads.split_whitespace().collect();
    let options = spec(text);
    Box::new(move |arguments| {
        let Some((_, rest)) = leading(arguments, &options) else {
            return false;
        };
        let Some(command) = rest.first() else {
            return none;
        };
        command.fixed() && names.contains(&command[..]) && parse(&rest[1..], &options).is_some()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn word(text: &str) -> Word {
        Word::new(text)
    }
    fn texts(words: &[Word]) -> Vec<&str> {
        words.iter().map(|w| &w[..]).collect()
    }
    fn values(seen: &Seen) -> Vec<(String, Vec<String>)> {
        let mut all: Vec<_> = seen
            .iter()
            .map(|(name, values)| {
                (
                    name.clone(),
                    values.iter().map(|v| v.text.clone()).collect(),
                )
            })
            .collect();
        all.sort();
        all
    }
    fn owned(pairs: &[(&str, &[&str])]) -> Vec<(String, Vec<String>)> {
        let mut all: Vec<_> = pairs
            .iter()
            .map(|(n, v)| ((*n).to_owned(), v.iter().map(|s| (*s).to_owned()).collect()))
            .collect();
        all.sort();
        all
    }

    #[test]
    fn an_option_takes_its_value_as_described() {
        use Takes::*;
        let options = spec("ab k: u? --flag --value= --joined== --maybe? --next+ #");
        let expected: Options = [
            ("-a", Nothing),
            ("-b", Nothing),
            ("-k", Next),
            ("-u", Attached),
            ("--flag", Nothing),
            ("--value", Next),
            ("--joined", Joined),
            ("--maybe", Attached),
            ("--next", NextIfAny),
            ("-#", Nothing),
        ]
        .into_iter()
        .map(|(n, t)| (n.to_owned(), t))
        .collect();
        assert_eq!(options, expected);
        let parsed = |list: &[&str]| {
            let words: Vec<Word> = list.iter().map(|t| word(t)).collect();
            parse(&words, &options).map(|(seen, found)| {
                (
                    values(&seen),
                    texts(&found)
                        .into_iter()
                        .map(str::to_owned)
                        .collect::<Vec<_>>(),
                )
            })
        };
        let case = |list: &[&str], seen: &[(&str, &[&str])], found: &[&str]| {
            let want = (owned(seen), found.iter().map(|s| (*s).to_owned()).collect());
            assert_eq!(parsed(list), Some(want), "{list:?}");
        };
        case(
            &["-ab", "-k", "1", "x"],
            &[("-a", &[""]), ("-b", &[""]), ("-k", &["1"])],
            &["x"],
        );
        // A value may begin with "-".
        case(
            &["-ak1", "-k", "-a"],
            &[("-a", &[""]), ("-k", &["1", "-a"])],
            &[],
        );
        case(
            &["-u", "x", "-ux", "--maybe", "y", "--maybe=z"],
            &[("-u", &["", "x"]), ("--maybe", &["", "z"])],
            &["x", "y"],
        );
        case(
            &["--value", "1", "--value=2", "--joined=3"],
            &[("--value", &["1", "2"]), ("--joined", &["3"])],
            &[],
        );
        case(&["--next", "x", "--next"], &[("--next", &["x", ""])], &[]);
        case(&["-5", "x", "--", "-z"], &[("-#", &["5"])], &["x", "-z"]);
        for list in [
            &["-z"][..],
            &["--unknown"],
            &["--val=1"],
            &["--flag=1"],
            &["--joined", "3"],
            &["--joined"],
            &["--value"],
            &["-k"],
        ] {
            assert_eq!(parsed(list), None, "{list:?}");
        }
        // What bash may still make of a word decides where it may stand.
        let flagged = |text: &str, set: fn(&mut Word)| {
            let mut made = word(text);
            set(&mut made);
            made
        };
        let split = flagged("\0", |w| (w.expands, w.split) = (true, true));
        let option = flagged("\0", |w| (w.expands, w.option) = (true, true));
        let vanish = flagged("\0", |w| (w.expands, w.vanish) = (true, true));
        let several = flagged("./*", |w| (w.several, w.pattern) = (true, true));
        let attached = flagged("-k\0", |w| w.expands = true);
        assert!(parse(std::slice::from_ref(&split), &options).is_none());
        assert!(parse(std::slice::from_ref(&option), &options).is_none());
        assert!(parse(&[word("-k"), vanish.clone()], &options).is_none());
        assert!(parse(&[attached], &options).is_none()); // an attached value that may be empty
        assert!(parse(&[word("-k"), several], &options).is_none()); // may be several words
        assert!(parse(&[word("-k"), option.clone()], &options).is_some());
        assert!(parse(&[word("--"), option], &options).is_some());
        assert!(parse(&[word("--"), split], &options).is_none());
        let words = ["-a", "-k", "1", "verb", "-z"].map(word);
        let (seen, rest) = leading(&words, &options).expect("leading");
        assert_eq!(values(&seen), owned(&[("-a", &[""]), ("-k", &["1"])]));
        assert_eq!(texts(&rest), ["verb", "-z"]);
        assert!(leading(&[vanish, word("verb")], &options).is_none());
    }
}
