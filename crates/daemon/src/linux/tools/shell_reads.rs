//! Tell which shell command lines only read: the `read` verdict for `run_command`.
//!
//! A user who approves every change (`approval_policy` "changes") is not asked
//! about a command that only looks, so this must never call a writing command a
//! read. It is an allowlist in the spirit of Happy Bot KDE `shell_reads.py`, but
//! deliberately narrower: anything it does not follow is `change`, which only
//! means the user may be asked more often. Followed: plain words in single or
//! double quotes without expansions, simple commands joined by `;`, `&&`, `||`,
//! `|`, `&` or new lines, output only to `/dev/null`, `/dev/stdout`,
//! `/dev/stderr` or another descriptor, and input from a file. Refused: any `$`
//! or backquote (variables and substitutions), subshells and groups,
//! here-documents, process substitution, backslashes, control keywords, and
//! leading assignments other than output-shaping ones (`LC_*`, `LANG`, `TZ`, ...).
//! The program must be named bare or in a system folder and be in `ALWAYS` (no
//! option writes or starts anything, the reference's list) or match one of the
//! narrow rules below (`find` without actions, `date` without setting the
//! clock, read-only `git` verbs, `sort` without an output file, `uniq` with at
//! most one operand, bare `env`); a file-name pattern is not accepted in those
//! rules, since it could expand to an option.
//! Pure functions, no I/O.

const ALWAYS: &[&str] = &[
    "cat",
    "tac",
    "nl",
    "ls",
    "dir",
    "grep",
    "egrep",
    "fgrep",
    "head",
    "tail",
    "wc",
    "cut",
    "tr",
    "column",
    "fold",
    "rev",
    "strings",
    "od",
    "hexdump",
    "echo",
    "true",
    "false",
    "pwd",
    "cd",
    "id",
    "whoami",
    "groups",
    "uname",
    "uptime",
    "cal",
    "df",
    "du",
    "free",
    "ps",
    "pidof",
    "top",
    "seq",
    "sleep",
    "stat",
    "which",
    "whereis",
    "type",
    "realpath",
    "readlink",
    "basename",
    "dirname",
    "printenv",
    "locale",
    "getent",
    "lsblk",
    "lscpu",
    "lsusb",
    "lspci",
    "lsmod",
    "lsof",
    "findmnt",
    "diff",
    "cmp",
    "comm",
    "md5sum",
    "sha1sum",
    "sha256sum",
    "sha512sum",
    "b2sum",
    "cksum",
    "jq",
    "more",
    "kreadconfig5",
    "kreadconfig6",
    "lsattr",
    "nproc",
    "arch",
    "glxinfo",
    "clinfo",
    "fc-list",
    "fc-match",
];
const SYSTEM_FOLDERS: &[&str] = &["", "/usr/bin", "/bin", "/usr/sbin", "/sbin"];
const HARMLESS: &[&str] = &[
    "LC_ALL", "LANG", "LANGUAGE", "TZ", "COLUMNS", "LINES", "NO_COLOR", "TERM",
];
const KEYWORDS: &[&str] = &[
    "if", "then", "else", "elif", "fi", "for", "while", "until", "do", "done", "case", "esac",
    "function", "select", "coproc", "in",
];
const WRITABLE: &[&str] = &["/dev/null", "/dev/stdout", "/dev/stderr"];
const FIND_FLAGS: &[&str] = &[
    "-daystart",
    "-depth",
    "-d",
    "-follow",
    "-ignore_readdir_race",
    "-noignore_readdir_race",
    "-mount",
    "-noleaf",
    "-xdev",
    "-help",
    "--help",
    "-version",
    "--version",
    "-warn",
    "-nowarn",
    "-empty",
    "-executable",
    "-false",
    "-true",
    "-nogroup",
    "-nouser",
    "-readable",
    "-writable",
    "-print",
    "-print0",
    "-ls",
    "-prune",
    "-quit",
    "-not",
    "-a",
    "-and",
    "-o",
    "-or",
    "-H",
    "-L",
    "-P",
];
const FIND_VALUED: &[&str] = &[
    "-maxdepth",
    "-mindepth",
    "-regextype",
    "-amin",
    "-anewer",
    "-atime",
    "-cmin",
    "-cnewer",
    "-ctime",
    "-fstype",
    "-gid",
    "-group",
    "-ilname",
    "-iname",
    "-inum",
    "-ipath",
    "-iregex",
    "-iwholename",
    "-links",
    "-lname",
    "-mmin",
    "-mtime",
    "-name",
    "-newer",
    "-path",
    "-perm",
    "-regex",
    "-samefile",
    "-size",
    "-type",
    "-uid",
    "-used",
    "-user",
    "-wholename",
    "-xtype",
    "-printf",
];
const GIT_VERBS: &[&str] = &[
    "status",
    "log",
    "diff",
    "show",
    "rev-parse",
    "ls-files",
    "blame",
    "shortlog",
    "describe",
];

#[derive(Debug)]
struct Word {
    text: String,
    pattern: bool,
}

/// The line's simple commands, or `None` when it holds something not followed.
fn commands(line: &str) -> Option<Vec<Vec<Word>>> {
    let chars: Vec<char> = line.chars().collect();
    let (mut all, mut words, mut word) = (vec![], vec![], None::<Word>);
    let mut pending: Option<String> = None;
    let finish = |word: &mut Option<Word>,
                  words: &mut Vec<Word>,
                  pending: &mut Option<String>|
     -> Option<()> {
        let Some(made) = word.take() else {
            return Some(());
        };
        let Some(op) = pending.take() else {
            words.push(made);
            return Some(());
        };
        let ok = match op.as_str() {
            ">" | ">>" | "&>" | "&>>" => !made.pattern && WRITABLE.contains(&made.text.as_str()),
            ">&" | "<&" => {
                made.text == "-"
                    || !made.text.is_empty() && made.text.bytes().all(|b| b.is_ascii_digit())
            }
            _ => {
                !made.pattern
                    && !made.text.starts_with("/dev/tcp/")
                    && !made.text.starts_with("/dev/udp/")
            }
        };
        ok.then_some(())
    };
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        match c {
            '$' | '`' | '\\' | '(' | ')' | '{' | '}' => return None,
            '\'' | '"' => {
                let end = chars[i + 1..].iter().position(|&d| d == c)? + i + 1;
                let inner: String = chars[i + 1..end].iter().collect();
                if c == '"' && inner.contains(['$', '`', '\\']) {
                    return None;
                }
                word.get_or_insert(Word {
                    text: String::new(),
                    pattern: false,
                })
                .text
                .push_str(&inner);
                i = end + 1;
            }
            ' ' | '\t' => {
                finish(&mut word, &mut words, &mut pending)?;
                i += 1;
            }
            '#' if word.is_none() => {
                i = chars[i..]
                    .iter()
                    .position(|&d| d == '\n')
                    .map_or(chars.len(), |n| i + n);
            }
            ';' | '|' | '&' | '\n' | '<' | '>' => {
                let digits = word.as_ref().is_some_and(|w| {
                    !w.text.is_empty() && !w.pattern && w.text.bytes().all(|b| b.is_ascii_digit())
                });
                if matches!(c, '<' | '>') && digits {
                    word = None;
                }
                finish(&mut word, &mut words, &mut pending)?;
                if pending.is_some() {
                    return None;
                }
                let rest: String = chars[i..chars.len().min(i + 3)].iter().collect();
                let op = [
                    "&>>", "<<<", "&>", "&&", "||", "|&", ">>", ">&", "<&", ">|", "<<", "<>", ";;",
                    ";", "|", "&", ">", "<", "\n",
                ]
                .into_iter()
                .find(|o| rest.starts_with(o))?;
                match op {
                    ";" | "\n" | "&&" | "||" | "|" | "|&" | "&" => {
                        if !words.is_empty() {
                            all.push(std::mem::take(&mut words));
                        }
                    }
                    ">" | ">>" | "&>" | "&>>" | ">&" | "<&" | "<" | "<<<" => {
                        pending = Some(op.into())
                    }
                    _ => return None,
                }
                i += op.chars().count();
            }
            _ => {
                let w = word.get_or_insert(Word {
                    text: String::new(),
                    pattern: false,
                });
                w.pattern |= matches!(c, '*' | '?' | '[');
                w.text.push(c);
                i += 1;
            }
        }
    }
    finish(&mut word, &mut words, &mut pending)?;
    if pending.is_some() {
        return None;
    }
    if !words.is_empty() {
        all.push(words);
    }
    Some(all)
}
fn plain(args: &[Word]) -> bool {
    args.iter().all(|w| !w.pattern)
}
fn find(args: &[Word]) -> bool {
    let mut i = 0;
    while i < args.len() {
        let word = args[i].text.as_str();
        i += 1;
        if FIND_VALUED.contains(&word) {
            if i >= args.len() {
                return false;
            }
            i += 1;
        } else if word.starts_with('-') && word.len() > 1 && !FIND_FLAGS.contains(&word) {
            return false;
        }
    }
    true
}
fn rule(program: &str, args: &[Word]) -> bool {
    let has = |list: &[&str]| {
        args.iter().any(|w| {
            list.iter()
                .any(|o| w.text == *o || w.text.starts_with(&format!("{o}=")))
        })
    };
    match program {
        "find" => plain(args) && find(args),
        "date" => {
            plain(args)
                && !has(&["-s", "--set", "-f", "--file"])
                && args
                    .iter()
                    .all(|w| w.text.starts_with('-') || w.text.starts_with('+'))
        }
        "git" => {
            plain(args)
                && args
                    .first()
                    .is_some_and(|w| GIT_VERBS.contains(&w.text.as_str()))
                && !has(&[
                    "--output",
                    "-o",
                    "--ext-diff",
                    "--textconv",
                    "--exec-path",
                    "--open-files-in-pager",
                    "-O",
                ])
                && !(args[0].text == "rev-parse" && has(&["--git-path"]))
        }
        "sort" => {
            plain(args)
                && !args.iter().any(|w| {
                    w.text.starts_with("-o")
                        || w.text.starts_with("--output")
                        || w.text.starts_with("--compress-program")
                        || w.text.starts_with("-T")
                        || w.text.starts_with("--temporary-directory")
                })
        }
        "uniq" => plain(args) && args.iter().filter(|w| !w.text.starts_with('-')).count() <= 1,
        "env" | "printenv" => args.is_empty() || program == "printenv",
        _ => ALWAYS.contains(&program),
    }
}
fn simple(mut words: &[Word]) -> bool {
    loop {
        let Some(head) = words.first() else {
            return false;
        };
        let assignment = head.text.split_once('=').filter(|(name, _)| {
            !name.is_empty() && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
        });
        if let Some((name, _)) = assignment {
            if !(HARMLESS.contains(&name) || name.starts_with("LC_")) || head.pattern {
                return false;
            }
            words = &words[1..];
        } else if matches!(
            head.text.as_str(),
            "!" | "time" | "builtin" | "command" | "nice"
        ) {
            if head.text == "command"
                && words
                    .get(1)
                    .is_some_and(|w| w.text == "-v" || w.text == "-V")
            {
                return words.len() <= 3;
            }
            words = &words[1..];
        } else {
            break;
        }
    }
    let program = &words[0];
    if program.pattern || KEYWORDS.contains(&program.text.as_str()) {
        return false;
    }
    let (folder, name) = program.text.rsplit_once('/').unwrap_or(("", &program.text));
    SYSTEM_FOLDERS.contains(&folder) && rule(name, &words[1..])
}
/// Whether every part of the command line only reads.
pub(super) fn reads(command: &str) -> bool {
    !command.contains(['\0', '\x01'])
        && commands(command).is_some_and(|all| !all.is_empty() && all.iter().all(|c| simple(c)))
}

#[cfg(test)]
mod tests {
    use super::reads;

    #[test]
    fn reading_forms() {
        for command in [
            "wc -l /home/u/Documents/crew-list.txt",
            "ls -la ~/Downloads 2>/dev/null | head -5",
            "cat 'a file.txt' && echo done",
            "git status && git log --oneline -3",
            "find . -name '*.txt' -type f",
            "LC_ALL=C sort -n data.txt | uniq -c",
            "date +%F",
            "grep -r needle . > /dev/null 2>&1",
            "du -sh * | sort -h",
        ] {
            assert!(reads(command), "{command}");
        }
    }
    #[test]
    fn writing_or_unfollowed_forms() {
        for command in [
            "touch x",
            "echo hi > notes.txt",
            "cat $FILE",
            "ls $(pwd)",
            "find . -delete",
            "find . -exec rm {} ;",
            "sort -o out.txt in.txt",
            "uniq in.txt out.txt",
            "git commit -m x",
            "git diff --output=x",
            "date -s 2020-01-01",
            "PATH=/tmp ls",
            "(ls)",
            "cat <<EOF",
            "env rm x",
            "./script.sh",
            "for f in a; do echo $f; done",
            "git log *",
            "",
        ] {
            assert!(!reads(command), "{command}");
        }
    }
}
