//! Tell which shell command lines only read: the `read` verdict for `run_command`.
//!
//! Port of Happy Bot KDE `shell_reads.py`, at parity. `shell::assess` asks
//! [`reads`] only after `shell_risk::danger` found nothing; a user who chose to
//! approve every change (`approval_policy` "changes") is then not asked about a
//! command that only looks. That promise holds only while `reads` never says yes
//! to a command that writes a file, changes a setting or starts another program,
//! so the rule is an allowlist, and whatever it cannot follow is not a read:
//!
//! - The line is read as bash reads it (`shell_read_line::commands`): simple
//!   commands, quotes and backslashes honoured, output only to a descriptor or
//!   `/dev/null`-like files; every command substitution must itself only read,
//!   followed to a depth of three.
//! - A variable may be set in front of a command only when it shapes output
//!   (`LC_ALL`, `TZ`, ...).
//! - The program is named bare or in a system folder, in so many letters. It is
//!   either in `shell_read_forms::ALWAYS` (no option of it writes or starts
//!   anything) or has a rule in `shell_read_forms::RULES` that names its reading
//!   forms; an option the rule does not name is not a read. `command`, `time`,
//!   `timeout`, `nice`, `builtin` and `!` are looked through.
//!
//! What this does not see, by design: a session variable whose value holds a
//! blank or begins with "-"; a program, alias or shell function of the user's
//! own that answers to a familiar name; what a program starts or reads because
//! the user's environment or configuration, or a repository's, says so (a
//! pager, `LESSOPEN`, git's `diff.external`, `TAR_OPTIONS`); and what a program
//! keeps for itself while it reads (a cache, a search history, git's refreshed
//! index). `shell_reads_tests` holds the forms that must and must not be reads.
//! Pure functions, no I/O.

use super::shell_read_forms::{ALWAYS, RULES};
use super::shell_read_line::commands;
use super::shell_read_options::Word;
use regex::Regex;
use std::sync::LazyLock;

const SYSTEM_FOLDERS: &[&str] = &["", "/usr/bin", "/bin", "/usr/sbin", "/sbin"];
const KEYWORDS: &[&str] = &[
    "if", "then", "else", "elif", "fi", "for", "while", "until", "do", "done", "case", "esac",
    "function", "select", "coproc", "in",
];
/// The deepest command substitution followed.
const DEPTH: usize = 3;
// Variables that only change how output is worded or laid out. PATH, PAGER or LESS would choose what runs.
static HARMLESS_VARIABLE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"\A(?:LC_[A-Z]+|LANG|LANGUAGE|TZ|COLUMNS|LINES|NO_COLOR|TERM)=[\p{L}\p{N}_.@:/+-]*\z",
    )
    .expect("harmless")
});
static ASSIGNMENT: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\A[A-Za-z_][A-Za-z0-9_]*\+?=").expect("assignment"));
static NICENESS: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\A(?:-\d+|-n-?\d+|--adjustment=-?\d+)\z").expect("niceness"));

/// How many words a wrapper in front of the program takes, `None` when the
/// first word is no wrapper, `Some(None)` when the wrapper's form is refused.
fn wrapper(words: &[Word]) -> Option<Option<usize>> {
    let head = &words[0];
    let second = words.get(1);
    Some(Some(
        if head.is(&["!", "time", "builtin"]) || HARMLESS_VARIABLE.is_match(head) {
            1
        } else if *head == "command"
            && let Some(second) = second.filter(|w| w.fixed() && !w.is(&["-v", "-V"]))
        {
            1 + usize::from(*second == "-p")
        } else if *head == "nice"
            && let Some(second) = second
        {
            if second.is(&["-n", "--adjustment"]) {
                3
            } else if NICENESS.is_match(second) {
                2
            } else {
                1
            }
        } else if *head == "timeout" {
            let mut skip = 1;
            while let Some(word) = words.get(skip).filter(|w| w.starts_with('-')) {
                if word.is(&["-s", "--signal", "-k", "--kill-after"]) {
                    skip += 2;
                } else if word.is(&["--preserve-status", "--foreground", "-v", "--verbose"])
                    || word.starts_with("--signal=")
                    || word.starts_with("--kill-after=")
                {
                    skip += 1;
                } else {
                    return Some(None);
                }
            }
            skip + 1 // the duration
        } else {
            return None;
        },
    ))
}

/// Whether one simple command only reads.
fn simple(mut words: &[Word]) -> bool {
    while words.first().is_some_and(Word::fixed) {
        let skip = match wrapper(words) {
            None => break,
            Some(None) => return false,
            Some(Some(skip)) => skip,
        };
        if !words.iter().take(skip).all(Word::fixed) {
            return false;
        }
        words = words.get(skip..).unwrap_or_default();
    }
    let Some(program) = words.first() else {
        return false;
    };
    if !program.fixed() || ASSIGNMENT.is_match(program) || program.is(KEYWORDS) {
        return false;
    }
    let (folder, name) = program.rsplit_once('/').unwrap_or(("", program));
    SYSTEM_FOLDERS.contains(&folder)
        && (ALWAYS.contains(name) || RULES.get(name).is_some_and(|rule| rule(&words[1..])))
}

fn reads_at(command: &str, depth: usize) -> bool {
    if command.contains(['\0', '\x01']) || depth > DEPTH {
        return false;
    }
    let line: Vec<char> = command.chars().collect();
    let Some((commands, inside)) = commands(&line, depth > 0) else {
        return false;
    };
    !commands.is_empty()
        && inside.iter().all(|text| reads_at(text, depth + 1))
        && commands.iter().all(|words| simple(words))
}

/// Whether every part of the command line only reads, by the rule in the header.
pub(super) fn reads(command: &str) -> bool {
    reads_at(command, 0)
}
