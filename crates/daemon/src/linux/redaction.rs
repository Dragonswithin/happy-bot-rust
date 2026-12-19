//! Hide secrets in text a model reads; ports the reference `redaction.py`
//! and `tool_storage.hide_values`/`hide_json`.
//!
//! [`redact`] is pattern matching for secrets of any origin. When the
//! answering model is hosted, `context::prepare` passes tool results and
//! shown application notes through it, replacing each with
//! `[hidden secret]`:
//! - PEM private key blocks;
//! - well-known token shapes (`sk-…`, GitHub, GitLab, Slack, AWS, Google and
//!   Hugging Face keys);
//! - `Authorization: Bearer|Basic|Token <value>` values;
//! - the value after a sensitive name in `name = value`, `name: value` and
//!   JSON `"name": "value"` forms, keeping the name.
//!
//! It can miss a secret in an unusual form; it is a safety net. [`credentials`]
//! lists the exact values Happy Bot itself holds (session token, API keys,
//! account passwords, header and environment values of tool servers), and
//! [`hide`]/[`hide_json`] replace them with `[hidden]` in every request,
//! whichever model answers.
use happy_bot_core::schema::Config;
use regex::Regex;
use serde_json::Value;
use std::sync::LazyLock;

pub(super) const HIDDEN: &str = "[hidden secret]";
const NAMES: &str = r"(?:[A-Za-z0-9_.-]*(?:password|passwd|passphrase|secret|token|api[_-]?key|apikey|access[_-]?key|private[_-]?key|auth))";

static PEM: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?s)-----BEGIN [A-Z0-9 ]*PRIVATE KEY-----.*?(?:-----END [A-Z0-9 ]*PRIVATE KEY-----|\z)",
    )
    .unwrap()
});
static TOKENS: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(concat!(
        r"\b(?:sk-(?:ant-)?[A-Za-z0-9_-]{20,}|gh[pousr]_[A-Za-z0-9]{20,}|github_pat_[A-Za-z0-9_]{20,}",
        r"|glpat-[A-Za-z0-9_-]{20,}|xox[abprs]-[A-Za-z0-9-]{10,}|AKIA[0-9A-Z]{16}|AIza[0-9A-Za-z_-]{35}",
        r"|hf_[A-Za-z0-9]{30,})\b"
    ))
    .unwrap()
});
static AUTH_HEADER: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?i)(authorization\s*[:=]\s*(?:bearer|basic|token)\s+)[^\s"',;]+"#).unwrap()
});
static JSON_VALUE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(&format!(r#"(?i)("{NAMES}"\s*:\s*")([^"]{{4,}})(")"#)).unwrap());
// The reference matches an optional quote and requires the same quote after
// the value (a backreference); the alternation is the same language.
static ASSIGNMENT: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(&format!(
        r#"(?i)(\b{NAMES}\b\s*[:=]\s*)(?:'([^\s'",;]{{4,}})'|"([^\s'",;]{{4,}})"|([^\s'",;]{{4,}}))"#
    ))
    .unwrap()
});

/// `text` with every secret it recognises replaced by [`HIDDEN`].
pub(super) fn redact(text: &str) -> String {
    let text = PEM.replace_all(text, HIDDEN);
    let text = TOKENS.replace_all(&text, HIDDEN);
    let text = AUTH_HEADER.replace_all(&text, format!("${{1}}{HIDDEN}"));
    let text = JSON_VALUE.replace_all(&text, format!("${{1}}{HIDDEN}${{3}}"));
    ASSIGNMENT
        .replace_all(&text, |c: &regex::Captures| {
            let quote = if c.get(2).is_some() {
                "'"
            } else if c.get(3).is_some() {
                "\""
            } else {
                ""
            };
            format!("{}{quote}{HIDDEN}{quote}", &c[1])
        })
        .into_owned()
}

/// Every credential value Happy Bot holds, longest first
/// (`tool_storage.credentials`).
pub(super) fn credentials(c: &Config, token: &str) -> Vec<String> {
    let mut values = vec![
        token.to_owned(),
        c.voice.api_key.clone(),
        c.photos.api_key.clone(),
        c.pictures.api_key.clone(),
        c.pim.dav.password.clone(),
        c.pim.mail.password.clone(),
        c.home.token.clone(),
    ];
    for model in c.models.values() {
        values.push(model.api_key.clone());
        values.extend(model.headers.values().cloned());
    }
    for server in c.tool_servers.values() {
        values.extend(server.headers.values().cloned());
        values.extend(server.env.values().cloned());
    }
    values.retain(|v| !v.is_empty());
    values.sort();
    values.dedup();
    values.sort_by_key(|v| std::cmp::Reverse(v.chars().count()));
    values
}

/// `text` with each of `values` replaced by `[hidden]`; a value shorter than
/// four characters only where it stands alone (`tool_storage.hide_values`).
pub(super) fn hide(text: &str, values: &[String]) -> String {
    let mut text = text.to_owned();
    for value in values {
        if !text.contains(value.as_str()) {
            continue;
        }
        if value.chars().count() >= 4 {
            text = text.replace(value.as_str(), "[hidden]");
        } else {
            text = alone(&text, value);
        }
    }
    text
}

/// Replace `value` where no word character touches it on either side.
fn alone(text: &str, value: &str) -> String {
    let word = |c: Option<char>| c.is_some_and(|c| c.is_alphanumeric() || c == '_');
    let mut out = String::with_capacity(text.len());
    let mut copied = 0;
    for (at, _) in text.match_indices(value) {
        let end = at + value.len();
        if word(text[..at].chars().last()) || word(text[end..].chars().next()) {
            continue;
        }
        out.push_str(&text[copied..at]);
        out.push_str("[hidden]");
        copied = end;
    }
    out.push_str(&text[copied..]);
    out
}

/// `value` with [`hide`] applied to every string and object key.
pub(super) fn hide_json(value: &Value, values: &[String]) -> Value {
    match value {
        Value::String(s) => Value::String(hide(s, values)),
        Value::Array(items) => Value::Array(items.iter().map(|v| hide_json(v, values)).collect()),
        Value::Object(map) => Value::Object(
            map.iter()
                .map(|(k, v)| (hide(k, values), hide_json(v, values)))
                .collect(),
        ),
        other => other.clone(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hides_the_reference_patterns() {
        let key = "-----BEGIN RSA PRIVATE KEY-----\nabc\n-----END RSA PRIVATE KEY-----";
        assert_eq!(redact(&format!("a {key} b")), "a [hidden secret] b");
        assert_eq!(
            redact("key sk-ant-abcdefghijklmnopqrstuvwxyz0123"),
            "key [hidden secret]"
        );
        assert_eq!(
            redact("Authorization: Bearer abc.def"),
            "Authorization: Bearer [hidden secret]"
        );
        assert_eq!(
            redact(r#"{"api_key": "abcd1234"}"#),
            r#"{"api_key": "[hidden secret]"}"#
        );
        assert_eq!(
            redact("password = 'hunter22'"),
            "password = '[hidden secret]'"
        );
        assert_eq!(
            redact("DB_PASSWORD=hunter22"),
            "DB_PASSWORD=[hidden secret]"
        );
        // An unmatched quote is not a value of its own (the reference's backreference).
        assert_eq!(redact("token = \"abcd"), "token = \"abcd");
        assert_eq!(redact("pass = x"), "pass = x");
    }

    #[test]
    fn hides_known_values_whole() {
        let values = vec!["s3cret-value".to_owned(), "ab1".to_owned()];
        assert_eq!(
            hide("x s3cret-value ab1 cab1 ab1_", &values),
            "x [hidden] [hidden] cab1 ab1_"
        );
        assert_eq!(
            hide_json(&serde_json::json!({"ab1": ["s3cret-value"]}), &values),
            serde_json::json!({"[hidden]": ["[hidden]"]})
        );
    }
}
