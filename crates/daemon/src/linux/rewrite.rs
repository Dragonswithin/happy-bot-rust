//! Rewriting the text the user selected (`POST /selection/rewrite`): fix its
//! grammar, shorten it, translate it, explain it or follow the user's own
//! instruction.
//!
//! One AI is asked once, with no tools. The selection was read from the
//! user's application, so the `agent.app_context` privacy setting applies as
//! it does to tools that read inside applications: with the default (local),
//! only models on this computer or the user's own server are asked. Local Only
//! and each model's spending limit skip models, in the user's model order. A
//! model that fails or stops early hands the text to the next; the answering
//! model's usage is recorded (`accounting`). Nothing is saved.
//!
//! Models are asked to skip hidden reasoning (`thinking = "off"`), which keeps
//! short rewrites fast. The reply is cleaned of reasoning blocks, a fence or
//! quotes around the whole answer; a rewrite that replaces the selection gets
//! back its surrounding whitespace. "translate" asks for the text's language
//! on the first line so text already in the user's language can be refused
//! with a hint. The request awaits the model on the async runtime.
use super::{
    Session, accounting,
    api::{self, Fault, Input, Result},
    provider,
};
use happy_bot_core::schema::{Config, ContextPolicy, Model};
use regex::Regex;
use serde_json::json;
use std::sync::LazyLock;

const MAX_TEXT_CHARS: usize = 8000;
const MAX_INSTRUCTION_CHARS: usize = 300;
const REWRITE_SYSTEM: &str = "You rewrite text the user selected in one of their applications. Reply with the result only: no introduction, no quotes around it, no notes about what you changed. Keep the text's language, meaning, names, numbers, line breaks and formatting unless the task says otherwise. For spelling corrections, change only the misspelled words and keep the original punctuation.";
const EXPLAIN_SYSTEM: &str = "You explain text the user selected in one of their applications. Reply with the explanation only, in a few plain sentences, without repeating or rewriting the text.";
const LANGUAGES: [(&str, &str); 21] = [
    ("en", "English"),
    ("de", "German"),
    ("fr", "French"),
    ("es", "Spanish"),
    ("it", "Italian"),
    ("pt", "Portuguese"),
    ("nl", "Dutch"),
    ("pl", "Polish"),
    ("sv", "Swedish"),
    ("da", "Danish"),
    ("nb", "Norwegian"),
    ("fi", "Finnish"),
    ("cs", "Czech"),
    ("ru", "Russian"),
    ("uk", "Ukrainian"),
    ("tr", "Turkish"),
    ("ja", "Japanese"),
    ("zh", "Chinese"),
    ("ko", "Korean"),
    ("ar", "Arabic"),
    ("hi", "Hindi"),
];
static THINK: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)<(/?)think\s*>").unwrap());
static FENCE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?s)\A```[\w-]*\n(.*)\n```\z").unwrap());
static ENDING: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[.!?…。！？]+$").unwrap());

fn refuse(message: impl Into<String>) -> Fault {
    Fault::invalid(message)
}
/// The user's language as a name the model understands, from the locale.
fn user_language() -> String {
    let value = ["LC_ALL", "LC_MESSAGES", "LANG"]
        .iter()
        .find_map(|k| std::env::var(k).ok().filter(|v| !v.is_empty()))
        .unwrap_or_else(|| "en".into());
    let code = value.split('.').next().unwrap_or_default();
    let code = code.split('@').next().unwrap_or_default();
    let short = code.split('_').next().unwrap_or_default().to_lowercase();
    LANGUAGES
        .iter()
        .find(|(c, _)| *c == short)
        .map(|(_, n)| (*n).to_owned())
        .unwrap_or_else(|| {
            if matches!(code, "C" | "POSIX") {
                "English".into()
            } else {
                code.to_owned()
            }
        })
}
/// (what the model is asked to do, whether the result replaces the selection)
fn task(style: &str, instruction: &str) -> Result<(String, bool)> {
    let instruction: String = instruction
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(MAX_INSTRUCTION_CHARS)
        .collect();
    if !instruction.is_empty() {
        return Ok((format!("Do this with the text: {instruction}"), true));
    }
    let language = user_language();
    Ok(match style {
        "fix" => (
            "Correct the spelling, grammar and punctuation. Change nothing else.".into(),
            true,
        ),
        "shorter" => (
            "Make it shorter and clearer, keeping everything that matters.".into(),
            true,
        ),
        "translate" => (
            format!(
                "On the first line write only the English name of the language the text is written in. Then, from the second line, its translation into {language}."
            ),
            true,
        ),
        "explain" => (
            format!("Explain briefly, in {language}, what this text means or says."),
            false,
        ),
        other => return Err(refuse(format!("unknown way to rewrite: '{other}'"))),
    })
}
/// Models that may see text read from the user's applications, ranked for
/// a request of `input_tokens` without tools (`text_rewrite.allowed_models`).
fn allowed(c: &Config, input_tokens: u64) -> Vec<(String, Model)> {
    let names = c.model_order.iter().flatten().map(String::as_str).collect();
    let need = happy_bot_core::Need {
        tools: false,
        vision: false,
        input_tokens,
    };
    c.rank(names, need)
        .into_iter()
        .filter_map(|name| {
            let m = &c.models[name];
            let local = m.private();
            let shown = local || c.agent.app_context == ContextPolicy::Any;
            (!(c.agent.local_only && !local) && shown && accounting::check(name, m).is_ok())
                .then(|| (name.to_owned(), m.clone()))
        })
        .collect()
}
/// The reply without reasoning blocks, a fence or quotes around all of it.
pub(super) fn clean(reply: &str, source: &str) -> String {
    let mut tags: Vec<_> = THINK.captures_iter(reply).collect();
    // Literal tags from the selection that the answer keeps are not reasoning.
    let source_tags: Vec<bool> = THINK
        .captures_iter(source)
        .map(|c| c[1].is_empty())
        .collect();
    if !source_tags.is_empty()
        && tags.len() >= source_tags.len()
        && tags[tags.len() - source_tags.len()..]
            .iter()
            .map(|c| c[1].is_empty())
            .eq(source_tags.iter().copied())
    {
        tags.truncate(tags.len() - source_tags.len());
    }
    let (mut start, mut thinking, mut visible) = (0, false, String::new());
    for tag in &tags {
        let whole = tag.get(0).unwrap();
        let closing = !tag[1].is_empty();
        if !thinking {
            if closing {
                visible.clear(); // An opening tag began before the first chunk.
            } else {
                visible.push_str(&reply[start..whole.start()]);
            }
        }
        start = whole.end();
        thinking = !closing;
    }
    if thinking {
        return String::new();
    }
    visible.push_str(&reply[start..]);
    let mut text = visible.trim().to_owned();
    if !FENCE.is_match(source)
        && let Some(inner) = FENCE.captures(&text).map(|c| c[1].trim().to_owned())
    {
        text = inner;
    }
    let (first, last) = (text.chars().next(), text.chars().last());
    let source_pair = (source.chars().next(), source.chars().last());
    if text.chars().count() >= 2
        && matches!(
            (first, last),
            (Some('"'), Some('"'))
                | (Some('\''), Some('\''))
                | (Some('“'), Some('”'))
                | (Some('‘'), Some('’'))
        )
        && (first, last) != source_pair
    {
        let inner: String = text.chars().skip(1).collect();
        let mut inner: Vec<char> = inner.chars().collect();
        inner.pop();
        text = inner.into_iter().collect::<String>().trim().to_owned();
    }
    text
}
fn keep_ending(source: &str, result: String) -> String {
    match ENDING.find(source) {
        Some(end) if result.chars().last().is_some_and(char::is_alphanumeric) => {
            result + end.as_str()
        }
        _ => result,
    }
}
fn translation(reply: &str) -> Result<String> {
    let (first, rest) = reply.split_once('\n').unwrap_or((reply, ""));
    let language = first
        .trim()
        .trim_matches(['*', ':', '.'])
        .trim()
        .to_lowercase();
    let mine = user_language();
    if language == mine.to_lowercase() {
        return Err(refuse(format!(
            "It is already in {mine}. Type the language you want instead, for example “translate into French”, and press Enter."
        )));
    }
    Ok(clean(rest, ""))
}
async fn rewrite(c: &Config, text: &str, style: &str, instruction: &str) -> Result {
    let trimmed = text.trim();
    let before = &text[..text.len() - text.trim_start().len()];
    let after = &text[text.trim_end().len()..];
    if trimmed.is_empty() {
        return Err(refuse(
            "Nothing is selected. Select some text first, then try again.",
        ));
    }
    if trimmed.chars().count() > MAX_TEXT_CHARS {
        return Err(refuse(format!(
            "That is too much text at once (at most {MAX_TEXT_CHARS} characters)."
        )));
    }
    let (wording, replaces) = task(style, instruction)?;
    let messages = [
        json!({"role":"system","text":if replaces {REWRITE_SYSTEM} else {EXPLAIN_SYSTEM}}),
        json!({"role":"user","text":format!("Task: {wording}\n\nText:\n{trimmed}")}),
    ];
    // As `context_meter.estimate` counts two messages without tools.
    let chars = messages
        .iter()
        .map(|m| m["text"].as_str().unwrap_or_default().chars().count())
        .sum::<usize>();
    let models = allowed(c, (chars.div_ceil(3) + 4 * messages.len()) as u64);
    if models.is_empty() {
        return Err(refuse(
            "No AI may see text from your applications. Add an AI on this computer, or allow online AIs to see what Happy Bot reads in your apps (Behaviour page).",
        ));
    }
    let mut problems = vec![];
    for (name, mut model) in models {
        model.thinking = "off".into();
        let reply = match provider::complete(&model, &messages, &[], &mut ()).await {
            Ok(reply) => reply,
            Err(e) => {
                problems.push(format!("{name}: {}", e.message));
                continue;
            }
        };
        let (alias, priced, usage) = (name.clone(), model.clone(), reply.usage);
        let _ = api::blocking(move || accounting::record(&alias, &priced, usage)).await;
        if reply.truncated {
            problems.push(format!("{name}: the answer was incomplete"));
            continue;
        }
        let raw = reply.message["text"].as_str().unwrap_or_default();
        let mut result = clean(raw, if replaces { trimmed } else { "" });
        if style == "translate" && instruction.trim().is_empty() {
            result = translation(&result)?;
        }
        if result.is_empty() {
            problems.push(format!("{name}: the answer was empty"));
            continue;
        }
        if style == "fix" && instruction.trim().is_empty() {
            result = keep_ending(trimmed, result);
        }
        let text = if replaces {
            format!("{before}{result}{after}")
        } else {
            result
        };
        return Ok(json!({"ok":true,"text":text,"model":name,"replaces":replaces}));
    }
    Err(refuse(format!(
        "No AI could do it ({}).",
        problems.join("; ")
    )))
}
pub(super) async fn route(s: &Session, r: &Input) -> Result {
    let config = s.settings().value.clone();
    rewrite(&config, r.arg("text"), r.arg("style"), r.arg("instruction")).await
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn cleaning_matches_the_reference() {
        assert_eq!(clean("<think>hm</think>Fixed text.", ""), "Fixed text.");
        assert_eq!(clean("reasoning</think> Answer", ""), "Answer");
        assert_eq!(clean("<think>never closed", ""), "");
        assert_eq!(clean("```\nbody\n```", "plain"), "body");
        assert_eq!(clean("```\nbody\n```", "```\nx\n```"), "```\nbody\n```");
        assert_eq!(clean("\"quoted\"", "quoted"), "quoted");
        assert_eq!(clean("\"kept\"", "\"kept\""), "\"kept\"");
        assert_eq!(
            clean("Keep <think> literal", "Keep <think> literal"),
            "Keep <think> literal"
        );
        assert_eq!(
            keep_ending("Hello there.", "Hello there".into()),
            "Hello there."
        );
        assert_eq!(keep_ending("Hi", "Hi".into()), "Hi");
    }
    #[test]
    fn tasks_and_instructions() {
        assert!(task("fix", "").unwrap().1);
        assert!(!task("explain", "").unwrap().1);
        assert_eq!(
            task("x", "  make   it formal ").unwrap().0,
            "Do this with the text: make it formal"
        );
        assert_eq!(
            task("bogus", "").unwrap_err().message,
            "unknown way to rewrite: 'bogus'"
        );
    }
}
