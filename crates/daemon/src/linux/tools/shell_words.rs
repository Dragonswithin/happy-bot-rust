//! Shell word and command splitting shared by the risk classifier.
//!
//! Port of the lexing helpers of Happy Bot KDE `shell_risk.py` and
//! `shell_reads.substitution_end`: POSIX word splitting with quotes and
//! backslashes like Python's `shlex.split` (`words`), splitting a line into
//! simple commands at `;`, `&&`, `||`, `|`, `&` and new lines outside quotes
//! (`split_commands`), setting command substitutions apart from the command
//! around them (`apart`), and dropping group brackets (`ungrouped`) and
//! control-structure words (`body`). Pure functions; malformed input yields
//! `None` or the text unchanged, and the classifier then errs toward `danger`.
use regex::Regex;
use std::sync::LazyLock;

static CONTROL: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"^\s*(?:(?:if|then|else|elif|do|while|until|!)\s+|(?:function\s+)?[A-Za-z_][\w-]*\s*\(\)\s*|function\s+[A-Za-z_][\w-]*\s*|\{\s+|case\s+\S+\s+in\s+|\(?[^\s()|;&<>]+\)\s+)",
    )
    .expect("control pattern")
});
pub(super) fn base(word: &str) -> &str {
    word.rsplit('/').next().unwrap_or(word)
}
/// POSIX word splitting with quotes and backslashes, like Python's `shlex.split`; `None` when unbalanced.
pub(super) fn words(text: &str) -> Option<Vec<String>> {
    let (mut out, mut word, mut quote, mut started) = (vec![], String::new(), None, false);
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match (quote, c) {
            (Some('\''), '\'') | (Some('"'), '"') => quote = None,
            (Some('"'), '\\') if matches!(chars.peek(), Some('"' | '\\' | '$' | '`' | '\n')) => {
                word.push(chars.next()?)
            }
            (Some(_), c) => word.push(c),
            (None, '\'' | '"') => {
                quote = Some(c);
                started = true;
            }
            (None, '\\') => {
                started = true;
                match chars.next()? {
                    '\n' => {}
                    next => word.push(next),
                }
            }
            (None, c) if c.is_whitespace() => {
                if started || !word.is_empty() {
                    out.push(std::mem::take(&mut word));
                }
                started = false;
            }
            (None, c) => word.push(c),
        }
    }
    if quote.is_some() {
        return None;
    }
    if started || !word.is_empty() {
        out.push(word);
    }
    Some(out)
}
/// Split on shell separators outside quotes; a backslash-newline joins lines.
pub(super) fn split_commands(line: &str) -> Vec<String> {
    let chars: Vec<char> = line.chars().collect();
    let (mut parts, mut current, mut quote) = (vec![], String::new(), None::<char>);
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if c == '\\' && quote != Some('\'') && chars.get(i + 1) == Some(&'\n') {
            i += 1;
        } else if let Some(q) = quote {
            current.push(c);
            if c == '\\' && q == '"' && i + 1 < chars.len() {
                i += 1;
                current.push(chars[i]);
            } else if c == q {
                quote = None;
            }
        } else if c == '\'' || c == '"' {
            quote = Some(c);
            current.push(c);
        } else if c == '\\' && i + 1 < chars.len() {
            current.push(c);
            current.push(chars[i + 1]);
            i += 1;
        } else {
            let two: String = chars[i..chars.len().min(i + 2)].iter().collect();
            let width = if two == "||" || two == "&&" {
                2
            } else if matches!(c, ';' | '|' | '&' | '\n') {
                1
            } else {
                0
            };
            if width > 0 && !(c == '&' && width == 1 && current.ends_with(['<', '>'])) {
                parts.push(std::mem::take(&mut current));
                i += width - 1;
            } else {
                current.push(c);
            }
        }
        i += 1;
    }
    parts.push(current);
    parts
        .into_iter()
        .map(|p| p.trim().to_owned())
        .filter(|p| !p.is_empty())
        .collect()
}
pub(super) fn substitution_end(line: &[char], mut at: usize) -> Option<usize> {
    let (mut depth, mut quote) = (1, None::<char>);
    while at < line.len() {
        let c = line[at];
        if let Some(q) = quote {
            if c == '\\' && q == '"' {
                at += 1;
            } else if c == q {
                quote = None;
            }
        } else if c == '\'' || c == '"' {
            quote = Some(c);
        } else if c == '\\' {
            at += 1;
        } else if c == '(' {
            depth += 1;
        } else if c == ')' {
            depth -= 1;
            if depth == 0 {
                return Some(at);
            }
        }
        at += 1;
    }
    None
}
/// The line with each command substitution taken out, then each substitution's own text.
pub(super) fn apart(line: &str, depth: usize) -> Vec<String> {
    let chars: Vec<char> = line.chars().collect();
    let (mut outer, mut texts, mut quote, mut i) = (String::new(), vec![], None::<char>, 0);
    while i < chars.len() {
        let c = chars[i];
        let mut span = None;
        if quote == Some('\'') {
            if c == '\'' {
                quote = None;
            }
        } else if c == '\\' {
            outer.extend(&chars[i..chars.len().min(i + 2)]);
            i += 2;
            continue;
        } else if c == '\'' || c == '"' {
            quote = if quote == Some(c) {
                None
            } else {
                quote.or(Some(c))
            };
        } else if c == '`' {
            span = chars[i + 1..]
                .iter()
                .position(|&d| d == '`')
                .map(|n| (i + 1, i + 1 + n));
        } else if c == '$' && chars.get(i + 1) == Some(&'(') {
            span = substitution_end(&chars, i + 2).map(|end| (i + 2, end));
        }
        match span {
            Some((start, end)) if depth < 8 => {
                texts.extend(apart(
                    &chars[start..end].iter().collect::<String>(),
                    depth + 1,
                ));
                outer.push('\x1a');
                i = end + 1;
            }
            _ => {
                outer.push(c);
                i += 1;
            }
        }
    }
    let mut all = vec![outer];
    all.extend(texts);
    all
}
pub(super) fn ungrouped(command: &str) -> &str {
    let mut text = command.trim().trim_start_matches(['(', '{', ' ', '\t']);
    while let Some(last) = text.chars().last() {
        let escaped = text.len() > 1 && text.as_bytes()[text.len() - 2] == b'\\';
        if !matches!(last, ')' | '{' | '}' | ' ' | '\t') || escaped {
            break;
        }
        text = &text[..text.len() - 1];
    }
    text
}
pub(super) fn body(mut command: &str) -> &str {
    while let Some(m) = CONTROL.find(command) {
        if m.end() == 0 {
            break;
        }
        command = &command[m.end()..];
    }
    command
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_and_commands_split_like_bash() {
        assert_eq!(
            words("a 'b c' \"d\\\"e\" f\\ g").unwrap(),
            ["a", "b c", "d\"e", "f g"]
        );
        assert!(words("echo 'open").is_none());
        assert_eq!(
            split_commands("a && b | c; d 2>&1"),
            ["a", "b", "c", "d 2>&1"]
        );
        assert_eq!(ungrouped("(cd x; ls)"), "cd x; ls");
        assert_eq!(body("if true"), "true");
        assert_eq!(apart("ls $(pwd) x", 0), ["ls \x1a x", "pwd"]);
    }
}
