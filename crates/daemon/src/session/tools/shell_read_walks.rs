//! The reading forms of programs that read their options in a way of their own
//! (find, tar, xxd, less, tree), for `shell_read_forms::RULES`.
//!
//! Port of the word-by-word rules of Happy Bot KDE `shell_read_forms.py`
//! (`_find`, `_tar`, `_xxd`, `_less`, `_tree`), same lists. getopt-style
//! descriptions (`shell_read_options::spec`) cannot say how these programs take
//! their words, so each rule walks the words the way its program does and
//! refuses any word it cannot place, and any word that may become something else
//! when the command runs where that would move the words after it. The lists
//! follow each program's manual and help text (findutils 4.11, GNU tar 1.35, xxd
//! 2026-06, less 710; tree from its manual). Pure functions, no I/O.

use super::shell_read_options::{Word, value_at};
use regex::Regex;
use std::{
    collections::{HashMap, HashSet},
    sync::LazyLock,
};

/// find: how many words each test, action and option takes. -delete, -exec,
/// -execdir, -ok, -okdir and the -fprint family are absent: they delete, start a
/// program or write a file.
static FIND: LazyLock<HashMap<&'static str, usize>> = LazyLock::new(|| {
    let flags = "-daystart -depth -d -follow -ignore_readdir_race -noignore_readdir_race -mount
        -noleaf -xdev -help --help -version --version -warn -nowarn -empty -executable -false -true
        -nogroup -nouser -readable -writable -print -print0 -ls -prune -quit -not -a -and -o -or -H
        -L -P";
    let valued = "-maxdepth -mindepth -regextype -files0-from -amin -anewer -atime -cmin -cnewer
        -ctime -context -fstype -gid -group -ilname -iname -inum -ipath -iregex -iwholename -links
        -lname -mmin -mtime -name -newer -path -perm -regex -samefile -size -type -uid -used -user
        -wholename -xtype -printf";
    let flags = flags.split_whitespace().map(|name| (name, 0));
    flags
        .chain(valued.split_whitespace().map(|name| (name, 1)))
        .collect()
});
static FIND_NEWER: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\A-newer[aBcm][aBcmt]\z").expect("newer"));
static FIND_OPTIMIZE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\A-O\d\z").expect("-O"));

/// find with tests and actions that only look. A test's value is whatever word
/// follows it, so it is taken with it, even when it begins with "-".
pub(super) fn find(arguments: &[Word]) -> bool {
    let mut at = 0;
    while at < arguments.len() {
        let word = &arguments[at];
        at += 1;
        if word.loose() {
            return false;
        }
        let mut takes = word.fixed().then(|| FIND.get(&word[..]).copied()).flatten();
        if takes.is_none() && word.fixed() && FIND_NEWER.is_match(word) {
            takes = Some(1);
        }
        if takes.is_none() && !(word.fixed() && FIND_OPTIMIZE.is_match(word)) {
            if word.starts_with('-') && word.chars().count() > 1 {
                return false;
            }
            continue; // a place to search, or one of ( ) ! ,
        }
        if takes.is_some_and(|n| n > 0) {
            if !value_at(arguments, at) {
                return false;
            }
            at += 1;
        }
    }
    true
}

const TAR_FLAGS: &[&str] = &[
    "--list",
    "--extract",
    "--get",
    "--to-stdout",
    "--gzip",
    "--gunzip",
    "--ungzip",
    "--bzip2",
    "--xz",
    "--zstd",
    "--lzma",
    "--verbose",
    "--wildcards",
    "--no-wildcards",
    "--ignore-case",
    "--no-ignore-case",
    "--anchored",
    "--no-anchored",
    "--help",
    "--version",
];
static TAR_BUNDLE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\A[A-Za-z]+\z").expect("tar"));

/// tar listing an archive (-t), or printing members to standard output (-x
/// with -O). -I, --to-command and --checkpoint-action start a program, an
/// archive named HOST:FILE goes through a remote shell, and any other
/// extraction writes files. The words are taken in tar's order, each value with
/// its option.
pub(super) fn tar(arguments: &[Word]) -> bool {
    if arguments.iter().any(|w| w.loose() || w.vanish || w.pattern) {
        return false;
    }
    let mut letters: Vec<char> = vec![];
    let mut archives: Vec<String> = vec![];
    let mut words = arguments.iter();
    // Give the next word to an option that takes one; false when there is none.
    let take = |letter: char, words: &mut std::slice::Iter<Word>, archives: &mut Vec<String>| {
        let Some(value) = words.next() else {
            return false;
        };
        if letter == 'f' {
            archives.push(value.text.clone());
        }
        true
    };
    if let Some(bundle) = arguments
        .first()
        .filter(|w| w.fixed() && TAR_BUNDLE.is_match(w))
    {
        words.next(); // the old form: "tar tzf archive"
        letters.extend(bundle.chars());
        for letter in bundle.chars().filter(|c| "fC".contains(*c)) {
            if !take(letter, &mut words, &mut archives) {
                return false;
            }
        }
    }
    while let Some(word) = words.next() {
        if *word == "--" {
            break;
        }
        if word.starts_with("--") {
            let (name, value) = match word.split_once('=') {
                Some((name, value)) => (name, Some(value)),
                None => (&word[..], None),
            };
            let valued = match name {
                "--file" => Some('f'),
                "--directory" => Some('C'),
                "--exclude" => Some(' '),
                _ => None,
            };
            if let Some(letter) = valued.filter(|_| word.fixed()) {
                if let Some(value) = value {
                    if name == "--file" {
                        archives.push(value.to_owned());
                    }
                } else if !take(letter, &mut words, &mut archives) {
                    return false;
                }
            } else if !(word.fixed() && word.is(TAR_FLAGS)) {
                return false;
            }
            letters.extend(match name {
                "--list" => Some('t'),
                "--extract" | "--get" => Some('x'),
                "--to-stdout" => Some('O'),
                _ => None,
            });
        } else if word.starts_with('-') && *word != "-" {
            if !word.fixed() {
                return false;
            }
            let mut cluster = word[1..].chars();
            while let Some(letter) = cluster.next() {
                letters.push(letter);
                if "fC".contains(letter) {
                    // The rest of the word is its value, or else the next word.
                    let rest: String = cluster.collect();
                    if !rest.is_empty() {
                        if letter == 'f' {
                            archives.push(rest);
                        }
                    } else if !take(letter, &mut words, &mut archives) {
                        return false;
                    }
                    break;
                }
            }
        }
    }
    if !letters.iter().all(|c| "txOzjJvfC".contains(*c)) || archives.iter().any(|a| a.contains(':'))
    {
        return false;
    }
    let has = |c: char| letters.contains(&c);
    (has('t') != has('x')) && (has('t') || has('O'))
}

/// xxd: the letters that take a value, with the rest of the long name after
/// which the value is the next word.
fn xxd_valued(letter: char) -> Option<&'static [&'static str]> {
    Some(match letter {
        'c' => &["ols"],
        'g' => &["roupsize"],
        'o' => &["ffset"],
        's' => &["kip", "eek"],
        'l' => &["en"],
        'n' => &["ame"],
        'R' => &[],
        _ => return None,
    })
}

/// xxd printing a dump. xxd knows an option by its first letter and stops at
/// the first word that is none; whatever follows that word, an option's name
/// included, is the file it writes. So the file to read must be the last word,
/// and surely one word, and each option must take its value the way xxd does:
/// "-s 4", "-seek 4" and "-skip 4" take the next word, "-s4" has it attached.
pub(super) fn xxd(arguments: &[Word]) -> bool {
    let mut at = 0;
    while at < arguments.len() {
        let word = &arguments[at];
        at += 1;
        if word.loose() || word.vanish {
            return false;
        }
        if *word == "-" || !word.starts_with('-') {
            return at == arguments.len() && !word.several;
        }
        if !word.fixed() || *word == "--" {
            return false;
        }
        // xxd reads "--cols" as "-cols".
        let name = if word.starts_with("--") {
            &word[1..]
        } else {
            &word[..]
        };
        let mut letters = name.chars().skip(1);
        let Some(letter) = letters.next() else {
            return false;
        };
        let rest: String = letters.collect();
        if "abeupiCdrEvt".contains(letter) || (letter == 'c' && rest.starts_with("apitalize")) {
            continue;
        }
        let Some(longer) = xxd_valued(letter) else {
            return false;
        };
        if rest.is_empty() || longer.iter().any(|tail| rest.starts_with(tail)) {
            // The value is the next word.
            if !value_at(arguments, at) {
                return false;
            }
            at += 1;
        }
    }
    true
}

static LESS_FLAGS: LazyLock<HashSet<&'static str>> = LazyLock::new(|| {
    "--quit-at-eof --QUIT-AT-EOF --force --quit-if-one-screen --hilite-search --HILITE-SEARCH
    --ignore-case --IGNORE-CASE --status-column --no-lessopen --long-prompt --LONG-PROMPT
    --line-numbers --LINE-NUMBERS --quiet --silent --QUIET --SILENT --raw-control-chars
    --RAW-CONTROL-CHARS --squeeze-blank-lines --chop-long-lines --underline-special
    --UNDERLINE-SPECIAL --version --hilite-unread --HILITE-UNREAD --no-init --tilde --mouse
    --incsearch --use-color --redraw-on-quit --file-size --follow-name --quit-on-intr"
        .split_whitespace()
        .collect()
});
static LESS_WORD: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(concat!(
        r"\A(?:-[aABcCdeEfFgGiIJKLmMnNqQrRsSuUVwWX~]+|-[bhjyz]\d+|-x\d+(?:,\d+)*|\+\d*[gGF]|\+\d+",
        r"|--(?:buffers|max-back-scroll|max-forw-scroll|jump-target|window|shift|wheel-lines)=\d+",
        r"|--tabs=\d+(?:,\d+)*|(?:-p|--pattern=|\+/)[^\x00-\x1f!|$\\]+)\z",
    ))
    .expect("less")
});

/// less showing files. less reads its options itself: in one word a "$" or the
/// letter after a number starts another option, -o and -O copy what is shown to
/// a file, a lesskey file or text can name a program to run, and a "+" word
/// holds commands, "!" and "|" among them. So a word is taken only whole, in one
/// of the plain forms of LESS_WORD, and the pattern of -p as written.
pub(super) fn less(arguments: &[Word]) -> bool {
    let mut at = 0;
    while at < arguments.len() {
        let word = &arguments[at];
        at += 1;
        if *word == "--" && word.fixed() {
            return !arguments[at..].iter().any(Word::loose);
        }
        if word.loose() {
            return false;
        }
        if *word == "-p" && word.fixed() {
            let Some(pattern) = arguments.get(at) else {
                return false;
            };
            if !pattern.fixed() || !LESS_WORD.is_match(&format!("-p{}", pattern.text)) {
                return false;
            }
            at += 1;
        } else if (word.starts_with('-') || word.starts_with('+'))
            && *word != "-"
            && !(word.fixed() && (LESS_FLAGS.contains(&word[..]) || LESS_WORD.is_match(word)))
        {
            return false;
        }
    }
    true
}

const TREE_FLAGS: &[&str] = &[
    "--inodes",
    "--device",
    "--noreport",
    "--nolinks",
    "--dirsfirst",
    "--filesfirst",
    "--si",
    "--du",
    "--prune",
    "--ignore-case",
    "--matchdirs",
    "--metafirst",
    "--gitignore",
    "--info",
    "--fromfile",
    "--fromtabfile",
    "--version",
    "--help",
];
const TREE_VALUED: &[&str] = &[
    "--filelimit",
    "--charset",
    "--timefmt",
    "--sort",
    "--gitfile",
    "--infofile",
    "--hintro",
    "--houtro",
];
static TREE_LEVEL: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\A-([A-Za-z]*)L\d+\z").expect("tree"));

/// tree printing a listing. -o names a file to write it to, and -R writes one
/// in every folder at the depth limit. A letter that takes a value takes the
/// next word, and the letters after it in the same word are still options.
pub(super) fn tree(arguments: &[Word]) -> bool {
    let mut at = 0;
    while at < arguments.len() {
        let word = &arguments[at];
        at += 1;
        if word.loose() {
            return false;
        }
        if word.starts_with("--") && word.fixed() {
            let known = match word.split_once('=') {
                Some((name, _)) => TREE_VALUED.contains(&name),
                None => word.is(TREE_FLAGS),
            };
            if !known {
                return false;
            }
        } else if word.starts_with('-') && word.chars().count() > 1 {
            // "-L2": the depth attached.
            let letters = match TREE_LEVEL.captures(word) {
                Some(level) => level[1].to_owned(),
                None => word[1..].to_owned(),
            };
            if !word.fixed()
                || !letters
                    .chars()
                    .all(|c| "adlfxqNQpugshDFvtcUriASnCXJLPIHT".contains(c))
            {
                return false;
            }
            for _ in letters.chars().filter(|c| "LPIHT".contains(*c)) {
                if !value_at(arguments, at) {
                    return false;
                }
                at += 1;
            }
        }
    }
    true
}
