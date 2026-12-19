//! sed scripts and awk programs: whether running one only reads, for `shell_reads`.
//!
//! Port of Happy Bot KDE `shell_read_scripts.py`. sed and awk are handed a
//! small program, and that program can write a file or start another program
//! although no option on the command line says so. [`sed_reads`] and
//! [`awk_reads`] are the rules of the two programs in
//! `shell_read_forms::RULES`. The script must be written out on the command
//! line: one that comes from a variable, a substitution or a file (`-f`) has not
//! been seen and is not a read.
//!
//! sed: no `-i` (edits the file in place). Each script is followed command by
//! command (`sed_script`): an address, then one of sed's commands. `w`, `W` and
//! the `w` flag of `s` write a file; `e` runs a command, whether named after it
//! or (a bare `e`, the `e` flag of `s`) text sed built itself. A script that
//! cannot be followed is not a read. The reference's `sed_runs`, which hands the
//! commands named after `e` to its danger check, is kept for tests only: the
//! Rust `shell_risk` judges sed's `e` with its own pattern.
//!
//! awk: no option that loads code or writes a file (`-f`, `-i`, `-l`, `-E`,
//! `-o`, `-p`, `-d`, `-D`), and one program text. The text is read past its
//! strings, regular expressions and comments (`awk_code`) and what is left may
//! hold no `|` (a pipe to or from a command), no `system`, no `@` (gawk loads
//! code and calls a function by its name with it), and `>` only as a
//! comparison: outside a `print` or `printf` statement, or inside brackets
//! within one. Whether a `/` divides or opens a regular expression follows awk's
//! own rule, the token before it; where awk versions disagree on where a regular
//! expression ends, the program is not a read. `--sandbox` is not taken as
//! proof: only gawk has it. The reference's regular expressions with
//! back-references and look-ahead are matched by hand here. Pure functions.

use super::shell_read_options::{Options, Word, leading, parse, spec};
use regex::Regex;
use std::{collections::HashMap, sync::LazyLock};

const SED_OPTIONS: &str = "nErsuz e: l: --quiet --silent --regexp-extended --separate --unbuffered
    --null-data --posix --debug --sandbox --expression= --line-length= --help --version";
static SED_READS: LazyLock<Options> = LazyLock::new(|| spec(SED_OPTIONS));
static DECIMAL: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\A\d\z").expect("decimal"));

/// Python's `\d` and `\s` for one character.
fn decimal(c: char) -> bool {
    DECIMAL.is_match(c.encode_utf8(&mut [0; 4]))
}
fn space(c: char) -> bool {
    c.is_whitespace() || ('\x1c'..='\x1f').contains(&c)
}

/// The end of a sed address starting at `script[at]`, if one does, and the
/// mark of a `\cREc` address: a line number (`N` or `N~M`), `$`, `/re/` or
/// `\cREc`, flags `I` and `M` after a regular expression.
///
/// `closing`: the mark that ends a `\cREc` address. The reference writes its
/// address pattern twice in one regular expression, so the second address of a
/// range is closed by the first address's mark (its `\1`), and is no address
/// when the first was not of that form. `None` here: the address's own mark;
/// `Some(None)`: no mark, so a `\c` address fails.
fn sed_address(
    script: &[char],
    at: usize,
    closing: Option<Option<char>>,
) -> Option<(usize, Option<char>)> {
    let run = |from: usize, keep: &dyn Fn(char) -> bool| {
        (from..script.len())
            .find(|&i| !keep(script[i]))
            .unwrap_or(script.len())
    };
    let flags = |from: usize| run(from, &|c| c == 'I' || c == 'M');
    match *script.get(at)? {
        c if decimal(c) => {
            let end = run(at, &decimal);
            if script.get(end) == Some(&'~') && script.get(end + 1).is_some_and(|c| decimal(*c)) {
                return Some((run(end + 1, &decimal), None));
            }
            Some((end, None))
        }
        '$' => Some((at + 1, None)),
        '/' => {
            let mut i = at + 1;
            loop {
                match script.get(i)? {
                    '/' => return Some((flags(i + 1), None)),
                    '\n' => return None,
                    '\\' if script.get(i + 1).is_some_and(|c| *c != '\n') => i += 2,
                    '\\' => return None,
                    _ => i += 1,
                }
            }
        }
        '\\' => {
            let own = *script.get(at + 1).filter(|c| **c != '\n')?;
            let mark = closing.unwrap_or(Some(own))?;
            // Items: a character that is not the mark, a backslash or a new line, or a
            // backslash and any character but a new line. The mark closes it; when the
            // mark is a backslash, the last place after whole items where one stands.
            let mut i = at + 2;
            let mut closes = vec![];
            while let Some(&c) = script.get(i) {
                if c == mark {
                    closes.push(i);
                }
                if c == '\\' && script.get(i + 1).is_some_and(|c| *c != '\n') {
                    i += 2;
                } else if c != mark && c != '\\' && c != '\n' {
                    i += 1;
                } else {
                    break;
                }
            }
            closes.last().map(|close| (flags(close + 1), Some(own)))
        }
        _ => None,
    }
}

/// `[\s;]*(?:ADDRESS(?:\s*,\s*(?:ADDRESS|[+~]\d+))?)?\s*!?\s*` at `at`: where the command starts.
fn sed_prefix(script: &[char], at: usize) -> usize {
    let skip = |from: usize, keep: &dyn Fn(char) -> bool| {
        (from..script.len())
            .find(|&i| !keep(script[i]))
            .unwrap_or(script.len())
    };
    let mut at = skip(at, &|c| space(c) || c == ';');
    if let Some((end, mark)) = sed_address(script, at, None) {
        at = end;
        let comma = skip(at, &space);
        if script.get(comma) == Some(&',') {
            let second = skip(comma + 1, &space);
            let step = (script.get(second).is_some_and(|c| *c == '+' || *c == '~')
                && script.get(second + 1).is_some_and(|c| decimal(*c)))
            .then(|| skip(second + 1, &decimal));
            let address = sed_address(script, second, Some(mark)).map(|(end, _)| end);
            if let Some(end) = address.or(step) {
                at = end;
            }
        }
    }
    at = skip(at, &space);
    if script.get(at) == Some(&'!') {
        at += 1;
    }
    skip(at, &space)
}

/// What one sed script does besides editing its output: the commands it names
/// after "e", and whether it writes a file or runs text it built itself. `None`
/// when the script cannot be followed.
fn sed_script(script: &str) -> Option<(Vec<String>, bool)> {
    let script: Vec<char> = script.chars().collect();
    let size = script.len();
    let line_end = |at: usize| {
        (at..size)
            .find(|&i| script[i] == '\n')
            .map_or(size, |i| i + 1)
    };
    let (mut runs, mut other, mut at) = (vec![], false, 0);
    while at < size {
        at = sed_prefix(&script, at);
        if at >= size {
            break;
        }
        let command = script[at];
        at += 1;
        if "{}=dDgGhHnNpPxzF".contains(command) {
            continue;
        }
        if "btT:qQlv".contains(command) {
            // A label or a number; sed ends it at a space, and so does this.
            while script.get(at).is_some_and(|c| *c == ' ' || *c == '\t') {
                at += 1;
            }
            while script
                .get(at)
                .is_some_and(|c| !space(*c) && *c != ';' && *c != '}')
            {
                at += 1;
            }
        } else if "aicrR#".contains(command) {
            at = line_end(at); // text, a file to read or a comment, to the end of the line
        } else if "wW".contains(command) {
            other = true;
            at = line_end(at);
        } else if command == 'e' {
            let end = line_end(at);
            let text: String = script[at..end].iter().collect();
            let text = text.trim_matches(space);
            if !text.is_empty() {
                runs.push(text.to_owned());
            }
            other = other || text.is_empty(); // a bare "e" runs the line sed has read
            at = end;
        } else if "sy".contains(command) {
            let mark = *script.get(at).filter(|c| **c != '\\' && **c != '\n')?;
            at += 1;
            for _ in 0..2 {
                loop {
                    match *script.get(at)? {
                        c if c == mark => break,
                        '\\' => {
                            script.get(at + 1)?;
                            at += 2;
                        }
                        '\n' => return None,
                        _ => at += 1,
                    }
                }
                at += 1;
            }
            if command == 's' {
                let start = at;
                while script
                    .get(at)
                    .is_some_and(|c| "gpiImMe0123456789".contains(*c))
                {
                    at += 1;
                }
                other = other || script[start..at].contains(&'e');
                if script.get(at) == Some(&'w') {
                    other = true;
                    at = line_end(at);
                }
            }
        } else {
            return None;
        }
    }
    Some((runs, other))
}

/// The scripts of a sed command line: every -e, or else the first operand.
/// `None` when the command uses an option that is not in `options`.
fn sed_scripts(arguments: &[Word], options: &Options) -> Option<Vec<Word>> {
    let (seen, operands) = parse(arguments, options)?;
    let scripts: Vec<Word> = ["-e", "--expression"]
        .iter()
        .flat_map(|name| seen.get(*name).into_iter().flatten().cloned())
        .collect();
    Some(if scripts.is_empty() {
        operands.into_iter().take(1).collect()
    } else {
        scripts
    })
}

/// The commands a sed command line names after "e" in its scripts.
#[cfg(test)]
pub(super) fn sed_runs(arguments: &[&str]) -> Vec<String> {
    let all = spec(&format!(
        "{SED_OPTIONS} i? f: --in-place? --file= --follow-symlinks"
    ));
    let words: Vec<Word> = arguments.iter().map(|text| Word::new(*text)).collect();
    let scripts = sed_scripts(&words, &all).unwrap_or_default();
    scripts
        .iter()
        .filter_map(|s| sed_script(s))
        .flat_map(|(runs, _)| runs)
        .collect()
}

/// sed whose scripts are written out and neither write a file nor run anything.
pub(super) fn sed_reads(arguments: &[Word]) -> bool {
    let Some(scripts) = sed_scripts(arguments, &SED_READS) else {
        return false;
    };
    !scripts.is_empty()
        && scripts.iter().all(|s| s.fixed() && !s.contains('\0'))
        && scripts
            .iter()
            .all(|s| sed_script(s).is_some_and(|(runs, other)| runs.is_empty() && !other))
}

static AWK_OPTIONS: LazyLock<Options> = LazyLock::new(|| {
    spec(
        "bcCIMnNOPrsStVhk F: v: e: L? --characters-as-bytes --traditional --copyright --bignum
        --trace --non-decimal-data --use-lc-numeric --optimize --no-optimize --posix --re-interval
        --sandbox --lint-old --version --help --csv --field-separator= --assign= --source= --lint?",
    )
});
/// After one of these words an expression begins, so a "/" there opens a regular expression.
const AWK_BEFORE_EXPRESSION: &[&str] = &["print", "printf", "return", "else", "do", "exit", "case"];
const AWK_CONTROL: &[&str] = &["if", "while", "for", "switch"];
// Python's "$" also matches before a final new line.
static LAST_NAME: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"([A-Za-z_][\p{L}\p{N}_]*)\n?\z").expect("name"));
static LAST_VALUE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"[\p{L}\p{N}_.]\n?\z").expect("value"));
static AWK_RUNS: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\||@|(?:\A|[^\p{L}\p{N}_])system(?:\z|[^\p{L}\p{N}_])").expect("runs")
});
static AWK_TOKEN: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"[A-Za-z_][\p{L}\p{N}_]*|[;{}()>]").expect("token"));

/// The index after the regular expression that starts at `program[at]` ("/"),
/// or `None` when it has no end on its line or when a "/" stands inside a
/// bracket expression, which gawk reads on and other awks end at.
fn awk_regex(program: &[char], at: usize) -> Option<usize> {
    // How deep in a bracket expression, by gawk's count, and where it opened.
    let (mut inside, mut opened) = (0, 0);
    let mut position = at + 1;
    while position < program.len() {
        match program[position] {
            '\\' => {
                if matches!(program.get(position + 1), None | Some('\n')) {
                    return None;
                }
                position += 1;
            }
            '\n' => return None,
            '[' if inside == 0 || program.get(position + 1) == Some(&':') => {
                inside += 1;
                if inside == 1 {
                    opened = position;
                }
            }
            ']' if inside > 0
                && !(position == opened + 1
                    || (position == opened + 2 && program[position - 1] == '^')) =>
            {
                inside -= 1;
            }
            '/' => return (inside == 0).then_some(position + 1),
            _ => {}
        }
        position += 1;
    }
    None
}

/// The last name in `text` and whether it is one of `names`.
fn last_name_in(text: &str, names: &[&str]) -> bool {
    LAST_NAME
        .captures(text)
        .is_some_and(|found| names.contains(&&found[1]))
}

/// The program with every string and regular expression emptied and every
/// comment removed, so that what is left is only what awk runs. `None` when the
/// text cannot be followed the same way by every awk.
fn awk_code(program: &str) -> Option<String> {
    let program: Vec<char> = program.chars().collect();
    let size = program.len();
    let mut code: Vec<char> = vec![];
    // Where a ")" stands in `code` -> whether it closes "if (", "while (" ...
    let mut control: HashMap<usize, bool> = HashMap::new();
    let mut opened: Vec<bool> = vec![];
    let tail = |code: &[char]| -> String {
        let text: String = code[code.len().saturating_sub(80)..].iter().collect();
        text.trim_end_matches([' ', '\t']).to_owned()
    };
    let mut at = 0;
    while at < size {
        let char = program[at];
        if char == '\\' || char == '\0' {
            return None; // a continued line, or text only known when the command runs
        }
        if char == '#' {
            at = (at..size).find(|&i| program[i] == '\n').unwrap_or(size);
        } else if char == '"' {
            let mut end = at + 1;
            loop {
                match *program.get(end)? {
                    '"' => break,
                    '\n' => return None,
                    '\\' => {
                        program.get(end + 1).filter(|c| **c != '\n')?;
                        end += 2;
                    }
                    _ => end += 1,
                }
            }
            code.extend(['"', '"']);
            at = end + 1;
        } else if char == '/' {
            // The end of the code so far is enough to tell what came before.
            let before = tail(&code);
            let blank = code.iter().all(|c| *c == ' ' || *c == '\t');
            let count = before.chars().count();
            if (before.is_empty() && !blank)
                || (count > 60 && before.trim_matches(['+', '-']).is_empty())
            {
                return None; // a longer run of blanks or signs than anyone writes
            }
            let last = before.chars().last();
            let signs = match last {
                Some(sign @ ('+' | '-')) => before.chars().rev().take_while(|c| *c == sign).count(),
                _ => 0,
            };
            let divides = if last == Some(')') {
                let closing = code
                    .iter()
                    .rposition(|c| *c != ' ' && *c != '\t')
                    .unwrap_or(0);
                !control.get(&closing).copied().unwrap_or(false)
            } else if signs > 0 {
                signs % 2 == 0 // "x++ / 2" divides; after "x + +" a value is still to come
            } else {
                matches!(last, Some(']' | '"'))
                    || (LAST_VALUE.is_match(&before)
                        && !last_name_in(&before, AWK_BEFORE_EXPRESSION))
            };
            if divides {
                code.push(char);
                at += 1;
                continue;
            }
            at = awk_regex(&program, at)?;
            code.extend([' ', '0', ' ']); // a value stands where the regular expression stood
        } else {
            if char == '(' {
                opened.push(last_name_in(&tail(&code), AWK_CONTROL));
            } else if char == ')' {
                control.insert(code.len(), opened.pop().unwrap_or(false));
            }
            code.push(char);
            at += 1;
        }
    }
    Some(code.into_iter().collect())
}

/// Whether awk code (from `awk_code`) can write a file or start a program.
fn awk_writes(code: &str) -> bool {
    if AWK_RUNS.is_match(&code.replace("||", "  ")) {
        return true;
    }
    // Inside a print statement, and how many brackets deep within it.
    let (mut printing, mut depth) = (false, 0);
    for token in AWK_TOKEN.find_iter(code) {
        match token.as_str() {
            "print" | "printf" => (printing, depth) = (true, 0),
            // A new line does not end the statement: one may follow a comma.
            ";" | "{" | "}" => printing = false,
            "(" => depth += 1,
            ")" => depth -= 1,
            ">" if printing && depth <= 0 => return true,
            _ => {}
        }
    }
    false
}

/// awk with one program, written out, that neither writes a file nor starts anything.
pub(super) fn awk_reads(arguments: &[Word]) -> bool {
    // awk takes no option after its program text.
    let Some((options, operands)) = leading(arguments, &AWK_OPTIONS) else {
        return false;
    };
    let given: Vec<&Word> = ["-e", "--source"]
        .iter()
        .flat_map(|name| options.get(*name).into_iter().flatten())
        .collect();
    if !given.is_empty()
        && !arguments[..arguments.len() - operands.len()]
            .iter()
            .all(Word::fixed)
    {
        return false;
    }
    let from_operand = given.is_empty();
    let programs: Vec<&Word> = if from_operand {
        operands.iter().take(1).collect()
    } else {
        given
    };
    if programs.len() != 1
        || (from_operand && !operands[0].fixed())
        || operands.iter().any(Word::loose)
    {
        return false;
    }
    awk_code(programs[0]).is_some_and(|code| !awk_writes(&code))
}
