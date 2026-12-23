//! Tell which PowerShell lines only look: the `read` verdict for `run_command` on Windows.
//!
//! `shell/powershell.rs` runs such a line without a question, but also without
//! network and without a folder it could change. The isolation keeps that
//! promise, so this list decides about the question alone. It is short on
//! purpose, and whatever it does not know is not a read:
//!
//! - One pipeline that starts with a command of `SOURCES` and goes on with those
//!   of `FILTERS`, with parameters written out as listed there.
//! - Values are plain words or quoted text. Variables, expressions, script
//!   blocks, redirection, a second command, and the typographic quotes and
//!   dashes that PowerShell takes for real ones are refused.
//! - A path is relative or on a drive with a letter. Another computer, the
//!   registry and devices are refused.
//!
//! Commands whose answer would be wrong inside the isolation, such as the list
//! of running programs, are left out. Pure functions, no I/O.

/// Names of one command and the parameters it may have. In a `SOURCES` command
/// with `paths` every value has to be an ordinary path.
struct Form {
    names: &'static [&'static str],
    parameters: &'static [&'static str],
    paths: bool,
    values: bool,
}
const FIND_TEXT: Form = Form {
    names: &["select-string", "sls"],
    parameters: &[
        "pattern",
        "path",
        "literalpath",
        "simplematch",
        "casesensitive",
        "context",
        "list",
        "allmatches",
        "notmatch",
    ],
    paths: true,
    values: true,
};
const SOURCES: &[Form] = &[
    Form {
        names: &["get-childitem", "gci", "ls", "dir"],
        parameters: &[
            "path",
            "literalpath",
            "filter",
            "include",
            "exclude",
            "recurse",
            "depth",
            "file",
            "directory",
            "hidden",
            "force",
            "name",
        ],
        paths: true,
        values: true,
    },
    Form {
        names: &["get-content", "gc", "cat", "type"],
        parameters: &[
            "path",
            "literalpath",
            "totalcount",
            "head",
            "first",
            "tail",
            "last",
            "raw",
            "encoding",
        ],
        paths: true,
        values: true,
    },
    Form {
        names: &["get-item", "gi", "test-path", "get-filehash"],
        parameters: &["path", "literalpath", "force", "pathtype", "algorithm"],
        paths: true,
        values: true,
    },
    Form {
        names: &["get-date"],
        parameters: &["format"],
        paths: false,
        values: true,
    },
    Form {
        names: &["get-location", "gl", "pwd", "whoami", "hostname"],
        parameters: &[],
        paths: false,
        values: false,
    },
    FIND_TEXT,
];
const FILTERS: &[Form] = &[
    Form {
        names: &["select-object", "select", "sort-object", "sort"],
        parameters: &[
            "property",
            "expandproperty",
            "first",
            "last",
            "skip",
            "unique",
            "descending",
        ],
        paths: false,
        values: true,
    },
    Form {
        names: &["measure-object", "measure"],
        parameters: &[
            "property",
            "line",
            "word",
            "character",
            "sum",
            "average",
            "minimum",
            "maximum",
        ],
        paths: false,
        values: true,
    },
    Form {
        names: &[
            "format-table",
            "ft",
            "format-list",
            "fl",
            "group-object",
            "group",
        ],
        parameters: &["property", "autosize", "wrap", "noelement"],
        paths: false,
        values: true,
    },
    Form {
        names: &["out-string", "convertto-json"],
        parameters: &["width", "depth", "compress"],
        paths: false,
        values: true,
    },
    FIND_TEXT,
];

struct Word {
    text: String,
    quoted: bool,
}

/// The commands of one pipeline, or `None` for anything but plain words.
fn pipeline(line: &str) -> Option<Vec<Vec<Word>>> {
    let mut commands = vec![vec![]];
    let mut rest = line.chars().peekable();
    while let Some(&next) = rest.peek() {
        match next {
            ' ' => {
                rest.next();
            }
            '|' => {
                rest.next();
                commands.push(vec![]);
            }
            '\'' | '"' => {
                rest.next();
                let mut text = String::new();
                loop {
                    match rest.next()? {
                        end if end == next => break,
                        // Text may hold what means something outside of quotes.
                        c if c.is_alphanumeric() || " ._-\\/:*?,=+~()[]{}#&%!@;<>|".contains(c) => {
                            text.push(c);
                        }
                        _ => return None,
                    }
                }
                if !matches!(rest.peek(), None | Some(' ' | '|')) {
                    return None;
                }
                commands.last_mut()?.push(Word { text, quoted: true });
            }
            _ => {
                let mut text = String::new();
                while let Some(c) = rest.next_if(|c| ![' ', '|'].contains(c)) {
                    if !c.is_alphanumeric() && !"._-\\/:*?,=+~".contains(c) {
                        return None;
                    }
                    text.push(c);
                }
                commands.last_mut()?.push(Word {
                    text,
                    quoted: false,
                });
            }
        }
    }
    Some(commands)
}
/// Whether every part of a value is a path on this computer.
fn ordinary(value: &str) -> bool {
    value.split(',').all(|path| {
        let mut start = path.chars();
        let (first, second, third) = (start.next(), start.next(), start.next());
        let slash = |c: Option<char>| matches!(c, Some('\\' | '/'));
        let path = if first.is_some_and(|c| c.is_ascii_alphabetic()) && second == Some(':') {
            if !slash(third) {
                return false;
            }
            &path[2..]
        } else {
            path
        };
        let mut start = path.chars();
        !path.contains(':')
            && !(slash(start.next()) && matches!(start.next(), Some('\\' | '/' | '?' | '.')))
    })
}
fn allowed(words: &[Word], forms: &[Form]) -> bool {
    let Some((command, words)) = words.split_first() else {
        return false;
    };
    let is = |names: &[&str], text: &str| names.iter().any(|n| n.eq_ignore_ascii_case(text));
    let Some(form) = forms
        .iter()
        .find(|form| !command.quoted && is(form.names, &command.text))
    else {
        return false;
    };
    words.iter().all(|word| match word.text.strip_prefix('-') {
        Some(name) if !word.quoted => is(form.parameters, name),
        _ => form.values && (!form.paths || ordinary(&word.text)),
    })
}

/// Whether the whole line only looks, by the rules in the header.
pub(super) fn reads(line: &str) -> bool {
    let Some(commands) = pipeline(line.trim()) else {
        return false;
    };
    let mut commands = commands.iter();
    commands.next().is_some_and(|first| allowed(first, SOURCES))
        && commands.all(|next| allowed(next, FILTERS))
}

#[cfg(test)]
mod tests {
    use super::reads;

    #[test]
    fn looking_around_is_a_read() {
        for line in [
            "Get-ChildItem",
            "dir C:\\Users\\Ada\\Documents -Recurse -File",
            "ls ~\\Downloads | Sort-Object Length -Descending | Select-Object -First 5 Name,Length",
            "Get-Content 'Notes (old).txt' -Tail 20",
            "Get-Content \"Grüße aus Köln.txt\" | Measure-Object -Line",
            "Get-ChildItem -Filter *.log | Select-String 'error; failed'",
            "Select-String -Path src/*.rs -Pattern TODO -SimpleMatch",
            "Get-FileHash D:/disk.iso -Algorithm SHA256",
            "Get-Date -Format 'HH:mm'",
            "  whoami ",
        ] {
            assert!(reads(line), "{line}");
        }
    }
    #[test]
    fn everything_else_asks() {
        for line in [
            "",
            "|",
            "Get-ChildItem |",
            "| Get-ChildItem",
            // Changes, other programs and a second command.
            "Remove-Item a.txt",
            "Get-ChildItem | Remove-Item",
            "Get-Content a.txt | Set-Content b.txt",
            "Get-ChildItem | Get-Content",
            "git status",
            "whoami /all",
            "Get-Content a.txt; Remove-Item a.txt",
            "Get-Content a.txt\nRemove-Item a.txt",
            "Get-Content a.txt && del a.txt",
            "Get-Content a.txt > b.txt",
            "& 'Get-Content' a.txt",
            "'Get-Content' a.txt",
            ".\\Get-Content a.txt",
            // Expressions run code.
            "Get-Content $(Remove-Item a.txt)",
            "Get-Content (Remove-Item a.txt)",
            "Get-Content \"$(Remove-Item a.txt)\"",
            "Get-Content \"a`nb\"",
            "Get-ChildItem | Select-Object @{n='x';e={Remove-Item a.txt}}",
            "Get-ChildItem | Where-Object { Remove-Item a.txt }",
            "Get-ChildItem $HOME",
            "Get-Content --% a.txt",
            // PowerShell takes these for quotes and dashes.
            "Get-Content ‘a.txt’",
            "Get-Content 'a’; Remove-Item b.txt; ’c'",
            "Get-Content a.txt –Wait",
            "Get-Content 'a'b",
            "Get-Content 'a.txt",
            // Parameters that are not on the list, also shortened ones.
            "Get-Content a.txt -Wait",
            "Get-Content a.txt -Stream x",
            "Get-ChildItem -Rec",
            "Get-ChildItem -Path:C:\\",
            // Other computers, the registry and devices.
            "Get-Content \\\\server\\share\\a.txt",
            "Get-Content '//server/share/a.txt'",
            "Get-Content a.txt,\\\\server\\share\\a.txt",
            "Get-Content C:\\\\server",
            "Get-Content \\??\\UNC\\server\\a",
            "Get-Content \\\\.\\pipe\\x",
            "Get-Content Microsoft.PowerShell.Core\\FileSystem::\\\\server\\a",
            "Get-ChildItem HKCU:\\Software",
            "Get-ChildItem Env:",
            "Get-Content a.txt:hidden",
            "Get-Content C:a.txt",
        ] {
            assert!(!reads(line), "{line}");
        }
    }
}
