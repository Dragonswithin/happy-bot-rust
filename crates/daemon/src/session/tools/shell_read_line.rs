//! Read a shell command line as bash reads it, for the `read` verdict of
//! `shell_reads`.
//!
//! Port of the line reader of Happy Bot KDE `shell_reads.py` (`_commands` and
//! `_Draft`). [`commands`] splits a line into simple commands joined by `;`,
//! `&&`, `||`, `|`, `|&`, `&` or a new line, honouring quotes and backslashes and
//! dropping the brackets of a subshell or group, and hands back the text of every
//! command substitution for `shell_reads` to judge in turn. Output may go only to
//! `/dev/null`, `/dev/stdout`, `/dev/stderr` or another descriptor; input may come
//! from a file.
//!
//! `None` ("unreadable", so not a read) for what is not followed: a process
//! substitution, a here-document, a function definition, a compound command
//! (`((`, and the keywords `shell_reads` refuses), `${...}` beyond a plain name
//! or a plain default of a session variable, arithmetic beyond plain numbers, an
//! escape in `$'...'` beyond the common ones, a backslash inside backquotes, a
//! line continued anywhere but between two words, and a redirection that writes
//! a file.
//!
//! A word is not always what it looks like: `shell_read_word::Draft` notes
//! what each word may still become while it is read. The output of a
//! command substitution is taken to be anything at all. The value of a session
//! variable (`HOME`, `USER`, `XDG_*` and a few more, [`session`]) is taken to be
//! one word that does not begin with "-", or nothing; every other variable is
//! treated like a substitution. Pure functions on a `char` slice, no I/O.

use super::shell_read_options::{Word, word_char};
use super::shell_read_word::{Draft, find};
use super::shell_words::substitution_end;
use regex::Regex;
use std::sync::LazyLock;

const WRITABLE: &[&str] = &["/dev/null", "/dev/stdout", "/dev/stderr"];
const OPERATORS: &[&str] = &[
    "&>>", "<<<", ";;&", "&>", "&&", "||", "|&", ">>", ">&", ">|", "<<", "<&", "<>", ";;", ";&",
    ";", "|", "&", ">", "<", "\n", "(", ")",
];
const SEPARATORS: &[&str] = &[";", "\n", "&&", "||", "|", "|&", "&"];
const REDIRECTIONS: &[&str] = &[">", ">>", "&>", "&>>", ">&", "<&", "<", "<<<"];
static DESCRIPTOR: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\A(?:\d+|-)\z").expect("fd"));

/// Variables the desktop session sets, whose value the line cannot change, with `XDG_*`.
const SESSION: &[&str] = &[
    "HOME",
    "USER",
    "LOGNAME",
    "HOSTNAME",
    "TMPDIR",
    "UID",
    "EUID",
    "SHELL",
    "LANG",
    "DISPLAY",
    "WAYLAND_DISPLAY",
];
/// The escapes of `$'...'` worked out here, and what each stands for.
const ESCAPED: &str = "ntr\\'\"abeEfv?";
const MEANS: &str = "\n\t\r\\'\"\x07\x08\x1b\x1b\x0c\x0b?";

/// Whether the variable is one the desktop session sets.
fn session(name: &str) -> bool {
    SESSION.contains(&name)
        || name.strip_prefix("XDG_").is_some_and(|rest| {
            !rest.is_empty() && rest.chars().all(|c| c.is_ascii_uppercase() || c == '_')
        })
}

/// The reader's state while it goes through one line.
struct Reader<'a> {
    line: &'a [char],
    commands: Vec<Vec<Word>>,
    inside: Vec<String>,
    words: Vec<Word>,
    draft: Option<Draft>,
    /// A redirection operator whose target is the next word.
    pending: Option<&'static str>,
    depth: i64,
}

/// The line's simple commands as lists of words, and the commands inside its
/// substitutions; `None` for what the header lists as not followed. `inner`: the
/// line is the inside of a command substitution, which must then be whole: every
/// bracket closed, and no comment running to its end (bash would read the
/// closing bracket of the substitution as part of that comment).
pub(super) fn commands(line: &[char], inner: bool) -> Option<(Vec<Vec<Word>>, Vec<String>)> {
    let mut reader = Reader {
        line,
        commands: vec![],
        inside: vec![],
        words: vec![],
        draft: None,
        pending: None,
        depth: 0,
    };
    reader.read(inner)?;
    Some((reader.commands, reader.inside))
}

impl Reader<'_> {
    fn starts(&self, at: usize, text: &str) -> bool {
        text.chars()
            .enumerate()
            .all(|(i, c)| self.line.get(at + i) == Some(&c))
    }
    fn draft(&mut self) -> &mut Draft {
        self.draft.get_or_insert_with(Draft::new)
    }
    fn text(&self, from: usize, to: usize) -> String {
        self.line[from..to].iter().collect()
    }

    fn end_word(&mut self) -> Option<()> {
        let Some(draft) = self.draft.take() else {
            return Some(());
        };
        let made = draft.word();
        let Some(operator) = self.pending.take() else {
            self.words.push(made);
            return Some(());
        };
        let allowed = match operator {
            ">" | ">>" | "&>" | "&>>" => made.fixed() && made.is(WRITABLE),
            // ">&file" writes both outputs to a file.
            ">&" | "<&" => made.fixed() && DESCRIPTOR.is_match(&made),
            // "<" opens a file to read, "<<<" passes the word itself.
            _ => {
                operator == "<<<"
                    || !(made.loose()
                        || made.starts_with("/dev/tcp/")
                        || made.starts_with("/dev/udp/"))
            }
        };
        allowed.then_some(())
    }
    fn end_command(&mut self) {
        if !self.words.is_empty() {
            self.commands.push(std::mem::take(&mut self.words));
        }
    }

    /// Read the expansion at `line[at]` ("$" or a backquote); the index after it.
    fn expand(&mut self, at: usize, quoted: bool) -> Option<usize> {
        let line = self.line;
        self.draft();
        if line[at] == '`' {
            let end = find(line, '`', at + 1)?;
            if line[at + 1..end].contains(&'\\') {
                return None;
            }
            self.inside.push(self.text(at + 1, end));
            self.draft().expansion(true, quoted);
            return Some(end + 1);
        }
        if self.starts(at, "$((") {
            // A name in arithmetic is worked out, and can run a command.
            let mut end = at + 3;
            while line
                .get(end)
                .is_some_and(|c| "0123456789+*/% -".contains(*c))
            {
                end += 1;
            }
            if !self.starts(end, "))") {
                return None;
            }
            self.draft().expansion(true, true); // one word, but perhaps a negative number
            return Some(end + 2);
        }
        if self.starts(at, "$(") {
            let end = substitution_end(line, at + 2)?;
            self.inside.push(self.text(at + 2, end));
            self.draft().expansion(true, quoted);
            return Some(end + 1);
        }
        if self.starts(at, "${") {
            let (end, known) = braced(line, at + 2)?;
            self.draft().expansion(!known, quoted);
            return Some(end);
        }
        if self.starts(at, "$[") {
            return None;
        }
        let name = |c: &char| c.is_ascii_alphanumeric() || *c == '_';
        let known = match line.get(at + 1) {
            Some(c) if c.is_ascii_alphabetic() || *c == '_' => {
                let end = (at + 1..line.len())
                    .find(|&i| !name(&line[i]))
                    .unwrap_or(line.len());
                Some((end, session(&self.text(at + 1, end))))
            }
            Some(c) if "0123456789@*#?$!-".contains(*c) => Some((at + 2, !"@*".contains(*c))),
            _ => None,
        };
        let Some((end, known)) = known else {
            self.draft().literal("$", true);
            return Some(at + 1);
        };
        self.draft().expansion(!known, quoted);
        Some(end)
    }

    /// A backslash before a new line joins two lines. Followed only between
    /// words: elsewhere it can join two halves of an operator or of "$(", which
    /// this reader would have taken apart.
    fn continued(&self, at: usize) -> Option<()> {
        (at == 0 || matches!(self.line[at - 1], ' ' | '\t' | '\n')).then_some(())
    }

    /// Read a double-quoted string whose opening quote is at `line[at]`; the index after it.
    fn double(&mut self, mut at: usize) -> Option<usize> {
        let line = self.line;
        self.draft().quotes();
        at += 1;
        while at < line.len() && line[at] != '"' {
            if line[at] == '\\' {
                match line.get(at + 1) {
                    Some('\n') => self.continued(at)?,
                    Some(&follow) if "\"\\$`".contains(follow) => {
                        self.draft().literal(&follow.to_string(), true)
                    }
                    _ => {
                        self.draft().literal("\\", true);
                        at -= 1;
                    }
                }
                at += 2;
            } else if matches!(line[at], '$' | '`') {
                at = self.expand(at, true)?;
            } else {
                self.draft().literal(&line[at].to_string(), true);
                at += 1;
            }
        }
        (at < line.len()).then_some(at + 1)
    }

    /// Read a $'...' string whose text starts at `line[at]`; the index after its closing quote.
    fn ansi(&mut self, mut at: usize) -> Option<usize> {
        let line = self.line;
        self.draft().quotes();
        while at < line.len() && line[at] != '\'' {
            if line[at] == '\\' {
                // "\x2d" is "-": only the common escapes are worked out here.
                let follow = *line.get(at + 1)?;
                let known = ESCAPED.chars().position(|c| c == follow);
                let escaped = MEANS.chars().nth(known?)?;
                self.draft().literal(&escaped.to_string(), true);
                at += 2;
            } else {
                self.draft().literal(&line[at].to_string(), true);
                at += 1;
            }
        }
        (at < line.len()).then_some(at + 1)
    }

    /// Read the operator at `line[at]`; the index after it.
    fn operator(&mut self, at: usize) -> Option<usize> {
        if self.starts(at, "<(") || self.starts(at, ">(") || self.starts(at, "((") {
            return None; // a process substitution, or arithmetic that can run a command
        }
        if matches!(self.line[at], '<' | '>')
            && let Some(draft) = &self.draft
        {
            if draft.digits && !draft.text.is_empty() {
                self.draft = None; // "2>": the number names a descriptor
            } else if draft.bare.last() == Some(&'}') {
                return None; // "{name}>file" sets a variable
            }
        }
        self.end_word()?;
        if self.pending.is_some() {
            return None; // an operator where the target of a redirection should be
        }
        let name = *OPERATORS.iter().find(|name| self.starts(at, name))?;
        if SEPARATORS.contains(&name) {
            self.end_command();
        } else if name == "(" {
            if !self.words.is_empty() {
                return None; // "name() { ...; }" defines a function, "x=(...)" an array
            }
            self.depth += 1;
        } else if name == ")" {
            self.end_command();
            self.depth -= 1;
            if self.depth < 0 {
                return None;
            }
        } else if REDIRECTIONS.contains(&name) {
            self.pending = Some(name);
        } else {
            return None; // a here-document, ">|", "<>", or the ";;" of a case
        }
        Some(at + name.chars().count())
    }

    fn read(&mut self, inner: bool) -> Option<()> {
        let line = self.line;
        let mut at = 0;
        while at < line.len() {
            let character = line[at];
            if character == '\\' {
                let follow = *line.get(at + 1)?;
                if follow == '\n' {
                    self.continued(at)?;
                } else {
                    self.draft().literal(&follow.to_string(), true);
                }
                at += 2;
            } else if character == '\'' {
                let end = find(line, '\'', at + 1)?;
                let text = self.text(at + 1, end);
                self.draft().quotes();
                self.draft().literal(&text, true);
                at = end + 1;
            } else if character == '"' {
                at = self.double(at)?;
            } else if self.starts(at, "$\"") {
                at = self.double(at + 1)?;
            } else if self.starts(at, "$'") {
                at = self.ansi(at + 2)?;
            } else if matches!(character, '$' | '`') {
                at = self.expand(at, false)?;
            } else if matches!(character, ' ' | '\t') {
                self.end_word()?;
                at += 1;
            } else if character == '#' && self.draft.is_none() {
                match find(line, '\n', at) {
                    Some(end) => at = end,
                    None if inner => return None,
                    None => break,
                }
            } else if ";|&<>\n()".contains(character) {
                at = self.operator(at)?;
            } else if matches!(character, '{' | '}')
                && self.draft.is_none()
                && self.words.is_empty()
                && self.pending.is_none()
                && matches!(line.get(at + 1), None | Some(' ' | '\t' | '\n' | ';'))
            {
                at += 1; // the brackets of a group, where a command starts: "{ ls; }"
            } else {
                self.draft().literal(&character.to_string(), false);
                at += 1;
            }
        }
        self.end_word()?;
        if self.pending.is_some() || self.depth != 0 {
            return None;
        }
        self.end_command();
        Some(())
    }
}

/// Read `${...}` whose text starts at `line[at]`, after the bracket: the index
/// after it and whether its value is a session variable's. Accepted: "${NAME}",
/// "${#NAME}", or "${NAME:-default}" with a session variable and a default of
/// plain path text or session variables (the reference's `_BRACED`, its
/// `(?![A-Za-z0-9_])` look-ahead done by hand).
fn braced(line: &[char], at: usize) -> Option<(usize, bool)> {
    let name = |c: char| c.is_ascii_alphanumeric() || c == '_';
    let run = |from: usize, keep: &dyn Fn(char) -> bool| {
        (from..line.len())
            .find(|&i| !keep(line[i]))
            .unwrap_or(line.len())
    };
    let text = |from: usize, to: usize| line[from..to].iter().collect::<String>();
    // "${NAME}" or "${#NAME}".
    let hash = line.get(at) == Some(&'#');
    let begin = at + usize::from(hash);
    if line
        .get(begin)
        .is_some_and(|c| c.is_ascii_alphabetic() || *c == '_')
    {
        let end = run(begin, &name);
        if line.get(end) == Some(&'}') {
            return Some((end + 1, hash || session(&text(begin, end))));
        }
    }
    // "${SESSION:-default}": the name ends where ":" or "-" follows it.
    let end = run(at, &|c: char| c.is_ascii_uppercase() || c == '_');
    if !session(&text(at, end)) {
        return None;
    }
    let mut at = end + usize::from(line.get(end) == Some(&':'));
    if line.get(at) != Some(&'-') {
        return None;
    }
    at += 1;
    loop {
        match line.get(at) {
            Some('$') => {
                let end = run(at + 1, &name);
                if !session(&text(at + 1, end)) {
                    return None;
                }
                at = end;
            }
            Some(&c) if word_char(c) || "./~".contains(c) => at += 1,
            Some('}') => return Some((at + 1, true)),
            _ => return None,
        }
    }
}
