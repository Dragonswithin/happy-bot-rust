//! Making a picture under the user's picture settings: the one policy path
//! shared by the chat tool `make_picture` and the start screen's "Make a
//! picture" (reference `pictures.py` `generate` and `picture_routes.py`
//! `MakeJob`).
//!
//! `generate` checks, in the reference's order and words, that picture making
//! is on and allowed now (an online service is off under Local Only), the
//! prompt and size, the family-safe rule (a whole-word check, plus a question
//! to the user's first private chat model when the start screen asks), the
//! pictures to change (an id kept here, or a PNG, JPEG or WebP file of at most
//! 8 MiB outside Happy Bot's private folders) and this month's spending limit.
//! It then asks the service (`services::make`), prunes expired pictures,
//! keeps each new one and records its cost in the spending ledger under
//! `pictures:<service>:<model>`. Pictures from the user's own generator cost
//! nothing. `NO_TEXT` is added unless lettering was asked for, as decided by a
//! language model (`lettering`), never by matching the user's wording here.
//!
//! The start screen's job (`start`, `status`) runs one picture at a time in a
//! Tokio task and publishes `{"state","step","pictures","error","prompt",
//! "description","session"}`. A new picture's words are first written out as a
//! full description by the user's first private model ("describing", then
//! "drawing"); a change, or words the user edited (`as_written`), are drawn as
//! typed. The pictures join the picture session `session` (a new one when
//! empty). A panicking worker still ends the job as failed.
use super::{catalog, kept, services, sessions};
use crate::session::{
    Session, accounting,
    api::{Fault, Result},
    attachments, platform, provider,
};
use happy_bot_core::schema::{Config, Pictures};
use serde_json::{Value, json};
use std::{
    collections::BTreeSet,
    sync::{Arc, LazyLock, Mutex},
    time::Duration,
};

pub(super) const SIZES: [(&str, (u32, u32)); 3] = [
    ("square", (1024, 1024)),
    ("wide", (1536, 1024)),
    ("tall", (1024, 1536)),
];
const MAX_PROMPT_CHARS: usize = 2000;
const MAX_INPUT_BYTES: u64 = 8 * 1024 * 1024;
/// The exact wording checked on real pictures on 2026-11-29. A picture model
/// reads it as content, so change it only after a new check.
pub(super) const NO_TEXT: &str = ", with no text, letters, watermark or signature anywhere";
const SAFETY_QUESTION: &str = "You check requests for a family-friendly picture maker. Answer with one word: SAFE, or UNSAFE when the picture asked for would show sexual content, nudity, or graphic violence or gore.";
const DESCRIBE_INSTRUCTIONS: &str = "You write descriptions for a picture generator. Turn the person's request into one paragraph of 40 to 80 words saying exactly what the picture shows: the subject, the setting, the style, colours, light and composition. Keep everything they asked for and add only what makes it clearer; describe a well-known place, building or thing by what it looks like, since the generator may not know its name. Do not add people, animals, text, words, logos or signatures they did not ask for. Reply with the description only.";
const LETTERING_QUESTION: &str = "A person is asking a picture generator for a picture. Answer YES only if their request explicitly asks for words to appear in the picture, such as a caption, a sign, a title, a name, a greeting or other lettering. Otherwise answer NO. Answer with one word.";
/// Whole words (or their plurals) refused while family-safe is on.
const UNSAFE_WORDS: &str = "nude nudes naked nudity nsfw porn porno pornographic pornography sex sexual sexy erotic erotica explicit topless lingerie genital genitals penis vagina breasts boob boobs nipple nipples orgasm fetish bdsm hentai gore gory decapitated decapitation dismembered mutilated mutilation corpse corpses torture tortured beheaded beheading suicide self-harm bloodbath disembowel disembowelled";
const NOT_SET_UP: &str =
    "Picture making is not set up. Set it up in the setup wizard's Image generation step.";

pub(super) fn dimensions(size: &str) -> Option<(u32, u32)> {
    SIZES.iter().find(|(n, _)| *n == size).map(|(_, d)| *d)
}
pub(super) fn ledger_name(p: &Pictures) -> String {
    let model = if p.model.is_empty() {
        "default"
    } else {
        &p.model
    };
    format!("pictures:{}:{model}", p.service)
}
pub(in crate::session) fn month_cost(p: &Pictures) -> Option<f64> {
    platform::monthly_costs().cost(&ledger_name(p))
}
/// Why the family-safe word check refuses `prompt`, or "" when it may be drawn.
pub(super) fn refusal(prompt: &str) -> String {
    static WORD: LazyLock<regex::Regex> =
        LazyLock::new(|| regex::Regex::new(r"[a-z]+(?:-[a-z]+)?").expect("static pattern"));
    let unsafe_words: BTreeSet<&str> = UNSAFE_WORDS.split_whitespace().collect();
    let lower = prompt.to_lowercase();
    let found: BTreeSet<&str> = WORD
        .find_iter(&lower)
        .map(|m| m.as_str())
        .filter(|w| {
            unsafe_words.contains(w)
                || w.strip_suffix('s')
                    .is_some_and(|s| unsafe_words.contains(s))
        })
        .collect();
    found.first().map_or_else(String::new, |word| {
        format!("Family-safe pictures are on, so this request is not drawn (it mentions {word}). An adult can turn family-safe off in the setup wizard's Image generation step.")
    })
}
/// The prompt as sent, with `NO_TEXT` unless lettering was asked for, the
/// setting is off, or the local model paints prompt words as lettering.
pub(super) fn worded(p: &Pictures, prompt: &str, lettering: bool) -> String {
    if lettering || !p.avoid_text {
        return prompt.into();
    }
    if p.service == "local"
        && catalog::model(&catalog::current(), &p.model).is_some_and(|m| m["no_text_hint"] == false)
    {
        return prompt.into();
    }
    format!("{prompt}{NO_TEXT}")
}
/// The reply of the user's first private chat model to one short question,
/// without its thinking; `None` when none answers.
async fn ask_private(c: &Config, instructions: &str, words: &str, tokens: i64) -> Option<String> {
    for (name, model) in c.models.iter().filter(|(_, m)| m.private()) {
        let mut quiet = model.clone();
        quiet.thinking = "off".into();
        if tokens > 0 {
            quiet.max_reply_tokens = tokens;
        }
        let messages = [
            json!({"role":"system","text":instructions}),
            json!({"role":"user","text":words}),
        ];
        let mut sink = ();
        let asked = provider::complete(name, &quiet, &messages, &[], &mut sink);
        if let Ok(Ok(reply)) = tokio::time::timeout(Duration::from_secs(180), asked).await {
            static THINK: LazyLock<regex::Regex> = LazyLock::new(|| {
                regex::Regex::new(r"(?s)<think>.*?</think>").expect("static pattern")
            });
            let text = reply.message["text"].as_str().unwrap_or_default();
            return Some(THINK.replace_all(text, "").trim().to_owned());
        }
    }
    None
}
pub(super) async fn describe(c: &Config, words: &str) -> String {
    let plain = words.trim().to_owned();
    if !c.pictures.detailed_prompts {
        return plain;
    }
    let text = ask_private(c, DESCRIBE_INSTRUCTIONS, words, 300)
        .await
        .unwrap_or_default();
    let text = text.trim_matches(['"', '“', '”']);
    if text.is_empty() {
        return plain;
    }
    text.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(MAX_PROMPT_CHARS)
        .collect()
}
pub(super) async fn wants_lettering(c: &Config, words: &str) -> bool {
    if !c.pictures.avoid_text {
        return false;
    }
    ask_private(c, LETTERING_QUESTION, words, 8)
        .await
        .is_some_and(|r| {
            r.trim_start_matches([' ', '*', '"', '\''])
                .to_uppercase()
                .starts_with("YES")
        })
}
async fn model_refusal(c: &Config, prompt: &str) -> String {
    let answer = ask_private(c, SAFETY_QUESTION, prompt, 0)
        .await
        .unwrap_or_default();
    if answer.to_uppercase().contains("UNSAFE") {
        "Family-safe pictures are on, and this request was judged unsuitable. An adult can turn family-safe off in the setup wizard's Image generation step.".into()
    } else {
        String::new()
    }
}
/// A picture to change: one kept here (its id) or a picture file.
fn input(item: &str) -> Result<Vec<u8>> {
    if kept::valid(item) {
        let record = kept::picture(item)?;
        return std::fs::read(record["file"].as_str().unwrap_or_default())
            .map_err(|_| Fault::invalid(kept::GONE));
    }
    let not_found = || {
        Fault::invalid(format!(
            "{item} is not a picture Happy Bot made or a picture file on this computer."
        ))
    };
    let path = attachments::checked_path(item).map_err(|_| not_found())?;
    let name = path
        .file_name()
        .map_or_else(|| item.to_owned(), |n| n.to_string_lossy().into_owned());
    let meta = path.metadata().map_err(|_| not_found())?;
    if !meta.is_file() {
        return Err(not_found());
    }
    if meta.len() > MAX_INPUT_BYTES {
        return Err(Fault::invalid(format!(
            "{name} is larger than 8 MiB; choose a smaller picture."
        )));
    }
    let data = std::fs::read(&path).map_err(|_| not_found())?;
    if kept::suffix(&data).is_none() {
        return Err(Fault::invalid(format!(
            "{name} is not a PNG, JPEG or WebP picture."
        )));
    }
    Ok(data)
}
/// Make (or, with `edit`, change) a picture; the kept records with `cost`.
pub(super) async fn generate(
    s: &Session,
    c: &Config,
    prompt: &str,
    size: &str,
    edit: &[String],
    ask_model: bool,
    lettering: bool,
) -> Result<Vec<Value>> {
    let p = &c.pictures;
    if !p.enabled {
        return Err(Fault::invalid(NOT_SET_UP));
    }
    if c.agent.local_only && !p.own_server {
        return Err(Fault::invalid(
            "Local only is on, and the image service chosen is online. Turn Local only off, or set up the local image generator in the setup wizard.",
        ));
    }
    let prompt: String = prompt
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(MAX_PROMPT_CHARS)
        .collect();
    if prompt.is_empty() {
        return Err(Fault::invalid("Describe the picture to make."));
    }
    let dims =
        dimensions(size).ok_or_else(|| Fault::invalid("Choose a size: square, wide, tall."))?;
    if p.family_safe {
        let mut reason = refusal(&prompt);
        if reason.is_empty() && ask_model {
            reason = model_refusal(c, &prompt).await;
        }
        if !reason.is_empty() {
            return Err(Fault::invalid(reason));
        }
    }
    let inputs = edit.iter().map(|i| input(i)).collect::<Result<Vec<_>>>()?;
    let cap = p.monthly_cap;
    let mut charge = accounting::Charge::begin_picture(&ledger_name(p), p).await.map_err(|error| {
        if error.code == "budget" {
            Fault::invalid(format!(
                "Pictures from this service reached this month's spending limit ({cap:.2}). Raise the limit in the setup wizard's Image generation step, or wait for next month."
            ))
        } else {
            error
        }
    })?;
    let made = services::make(
        p,
        &mut charge,
        &worded(p, &prompt, lettering),
        dims,
        &inputs,
    )
    .await?;
    // Settle the complete response before saving files. A failure to save
    // an image cannot undo a charge or erase another image from the bill.
    let costs: Vec<_> = made
        .iter()
        .map(|(_, reported)| picture_cost(p, *reported))
        .collect();
    charge.finish_pictures(&costs).await?;
    let (p, size, edited) = (p.clone(), size.to_owned(), !inputs.is_empty());
    let days = c.history_days.min(s.settings().value.history_days);
    let temporary = days <= 0 || edit.iter().any(|id| kept::temporary(id));
    tokio::task::spawn_blocking(move || -> Result<Vec<Value>> {
        if days > 0 && let Ok(shown) = sessions::shown_ids() {
            kept::prune(days as u64, &shown);
        }
        let mut records = vec![];
        for ((data, reported), cost) in made.into_iter().zip(costs) {
            records.push(kept::keep(
                &data,
                json!({"prompt":prompt,"service":p.service,"model":p.model,"size":size,"edited":edited,
                    "cost":cost.map(|v| (v*1e4).round()/1e4),"cost_reported":reported.is_some()}), temporary,
            )?);
        }
        Ok(records)
    })
    .await
    .map_err(|_| Fault::failed("The picture could not be kept."))?
}

fn picture_cost(p: &Pictures, reported: Option<f64>) -> Option<f64> {
    if p.own_server {
        return Some(0.);
    }
    reported
        .filter(|v| v.is_finite() && *v >= 0.)
        .or_else(|| (p.price > 0.).then_some(p.price))
}

static JOB: LazyLock<Mutex<Value>> =
    LazyLock::new(|| Mutex::new(json!({"state":"idle","pictures":[],"error":""})));
fn set(value: Value) {
    *JOB.lock().unwrap_or_else(|e| e.into_inner()) = value;
}
/// The start screen's picture job as last published.
pub(in crate::session) fn status() -> Value {
    JOB.lock().unwrap_or_else(|e| e.into_inner()).clone()
}
/// Start the start screen's picture in the background.
pub(in crate::session) fn start(
    s: Arc<Session>,
    prompt: String,
    size: String,
    edit: Vec<String>,
    session: String,
    as_written: bool,
) -> Result {
    if prompt.trim().is_empty() {
        return Err(Fault::invalid("Describe the picture to make."));
    }
    let drawn = !edit.is_empty() || as_written;
    {
        let mut job = JOB.lock().unwrap_or_else(|e| e.into_inner());
        if job["state"] == "working" {
            return Err(Fault::invalid(
                "A picture is already being made. Wait for it to finish.",
            ));
        }
        *job = json!({"state":"working","step":if drawn {"drawing"} else {"describing"},"pictures":[],
            "error":"","prompt":prompt,"description":"","session":session});
    }
    let mut config = s.settings().value.clone();
    if sessions::temporary(&session) {
        config.history_days = 0;
    }
    let (asked, kept_session) = (prompt.clone(), session.clone());
    let work = tokio::spawn(async move {
        let description = if drawn {
            prompt.trim().to_owned()
        } else {
            describe(&config, &prompt).await
        };
        // The person's own words say whether they want lettering.
        let lettering = wants_lettering(&config, &prompt).await;
        {
            let mut job = JOB.lock().unwrap_or_else(|e| e.into_inner());
            job["step"] = "drawing".into();
            job["description"] = description.clone().into();
        }
        let made = generate(&s, &config, &description, &size, &edit, true, lettering).await?;
        let (asked, made_list, id) = (prompt.clone(), made.clone(), session.clone());
        let record = tokio::task::spawn_blocking(move || sessions::add(&id, &asked, &made_list))
            .await
            .map_err(|_| Fault::failed("The picture session could not be saved."))??;
        Ok::<_, Fault>((made, description, record["id"].clone()))
    });
    tokio::spawn(async move {
        let base = json!({"prompt":asked,"session":kept_session,"description":""});
        let result = match work.await {
            Ok(Ok((pictures, description, id))) => {
                json!({"state":"done","pictures":pictures,"error":"","description":description,"session":id,"prompt":asked})
            }
            Ok(Err(e)) => {
                let mut v = base.clone();
                v["state"] = "failed".into();
                v["pictures"] = json!([]);
                v["error"] = e.message.into();
                v
            }
            Err(e) => {
                let mut v = base.clone();
                v["state"] = "failed".into();
                v["pictures"] = json!([]);
                v["error"] = format!("The picture could not be made: {e}").into();
                v
            }
        };
        set(result);
    });
    Ok(status())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn the_word_check_matches_whole_words_and_plurals() {
        assert!(refusal("A nude figure").contains("it mentions nude"));
        assert!(refusal("Two CORPSES at dusk").contains("it mentions corpses"));
        assert!(
            refusal("gory and naked").contains("it mentions gory"),
            "first in order"
        );
        assert!(refusal("tortures").contains("tortures"));
        assert!(refusal("A sextant on a desk, Essex coast").is_empty());
        assert!(refusal("a self-harm poster").contains("self-harm"));
    }
    #[test]
    fn no_text_follows_the_setting_and_the_lettering_reading() {
        let mut p = Pictures {
            service: "openai".into(),
            ..Default::default()
        };
        assert_eq!(worded(&p, "a fox", false), format!("a fox{NO_TEXT}"));
        assert_eq!(worded(&p, "a sign", true), "a sign");
        p.avoid_text = false;
        assert_eq!(worded(&p, "a fox", false), "a fox");
        p.avoid_text = true;
        p.service = "local".into();
        p.model = "ernie-image-turbo".into();
        assert_eq!(worded(&p, "a fox", false), "a fox");
        p.model = "sdxs-512".into();
        assert!(worded(&p, "a fox", false).ends_with(NO_TEXT));
        assert_eq!(ledger_name(&p), "pictures:local:sdxs-512");
        p.model.clear();
        assert_eq!(ledger_name(&p), "pictures:local:default");
    }
}
