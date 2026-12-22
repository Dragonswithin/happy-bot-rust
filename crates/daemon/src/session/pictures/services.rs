//! Asking an image service for a picture: one client per kind of service the
//! `pictures` settings name, ported from the reference `picture_services.py`
//! (checked against the providers' documentation on 2026-11-29).
//!
//! - `local` and `openai`: the OpenAI images API, `POST /v1/images/generations`
//!   (JSON) and `/v1/images/edits` (multipart, `image[]`), answering
//!   `data[].b64_json`. Happy Bot's own generator is started on demand first
//!   (`managed::ensure`) and asked for its model's own picture size and, for
//!   higher quality, twice its steps. OpenAI itself is asked for `medium` (or
//!   `high`) quality and priced from the reply's `usage` (`OPENAI_RATES`).
//! - `google`: Gemini `generateContent`, priced from `usageMetadata`.
//! - `openrouter`: its Images API; the reply's `usage.cost` is the cost.
//! - `automatic1111`: AUTOMATIC1111 and Forge, `txt2img` and `img2img`.
//! - `comfyui`: see `comfy.rs`.
//!
//! `make` returns `(bytes, cost)` pairs, the cost in US dollars when the reply
//! allows counting it exactly. `check` tests an address and key without making
//! a picture. Transport and failure wording live in `http.rs`, prices in
//! `costs.rs`. Every call is
//! async; nothing here touches the disk except reading the picture catalog.
use super::{
    catalog, comfy,
    costs::{google_cost, openai_cost},
    http::{self, invalid},
};
use crate::session::{accounting::Charge, api::Result, managed};
use base64::{
    Engine, alphabet,
    engine::{DecodePaddingMode, GeneralPurpose, GeneralPurposeConfig, general_purpose::STANDARD},
};
use happy_bot_core::schema::Pictures;
use serde_json::{Value, json};
use std::time::Duration;

pub(super) type Made = Vec<(Vec<u8>, Option<f64>)>;
pub(super) const DEFAULT_URLS: [(&str, &str); 3] = [
    ("openai", "https://api.openai.com"),
    ("google", "https://generativelanguage.googleapis.com"),
    ("openrouter", "https://openrouter.ai/api"),
];
pub(super) const DEFAULT_MODELS: [(&str, &str); 3] = [
    ("openai", "gpt-image-2"),
    ("google", "gemini-nano-banana-2.1"),
    ("openrouter", "openai/gpt-image-2"),
];
const EDIT_STRENGTH: f64 = 0.6;
pub(super) fn default(table: &[(&str, &'static str)], service: &str) -> &'static str {
    table
        .iter()
        .find(|(k, _)| *k == service)
        .map_or("", |(_, v)| v)
}
pub(super) fn higher(p: &Pictures) -> bool {
    p.quality == "higher"
}
fn v1(base: &str) -> String {
    let base = base.trim_end_matches('/');
    if base.ends_with("/v1") {
        base.into()
    } else {
        format!("{base}/v1")
    }
}
fn aspect((w, h): (u32, u32)) -> &'static str {
    if w == h {
        "1:1"
    } else if w > h {
        "3:2"
    } else {
        "2:3"
    }
}
/// Percent-encode one path segment, keeping only unreserved characters.
pub(super) fn segment(text: &str) -> String {
    text.bytes()
        .map(|b| {
            if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~') {
                (b as char).to_string()
            } else {
                format!("%{b:02X}")
            }
        })
        .collect()
}
pub(super) fn decode(value: &Value) -> Result<Vec<u8>> {
    let text = value
        .as_str()
        .filter(|s| !s.is_empty())
        .ok_or_else(|| invalid("The image service answered without a picture."))?;
    let text = if text.starts_with("data:") {
        text.split_once(',').map_or("", |(_, b)| b)
    } else {
        text
    };
    let clean: String = text.chars().filter(|c| !c.is_whitespace()).collect();
    let lenient = GeneralPurpose::new(
        &alphabet::STANDARD,
        GeneralPurposeConfig::new().with_decode_padding_mode(DecodePaddingMode::Indifferent),
    );
    lenient
        .decode(clean)
        .map_err(|_| invalid("The image service sent a picture that could not be read."))
}
fn openai_official(url: &str) -> bool {
    url::Url::parse(url).is_ok_and(|u| {
        u.scheme() == "https" && u.host_str() == Some("api.openai.com") && u.port().is_none()
    })
}
async fn openai(
    p: &Pictures,
    charge: &mut Charge,
    prompt: &str,
    size: (u32, u32),
    inputs: &[Vec<u8>],
) -> Result<Made> {
    let base = v1(&p.url);
    let model = if !p.model.is_empty() {
        p.model.clone()
    } else if p.own_server {
        String::new()
    } else {
        default(&DEFAULT_MODELS, "openai").into()
    };
    let official = openai_official(&base);
    let quality = if higher(p) { "high" } else { "medium" };
    let dims = format!("{}x{}", size.0, size.1);
    let found = if inputs.is_empty() {
        let mut body = json!({"prompt":prompt,"n":1,"size":dims,"output_format":"png"});
        if !model.is_empty() {
            body["model"] = model.clone().into();
        }
        if official {
            body["quality"] = quality.into();
        }
        http::post_json(
            p,
            charge,
            &format!("{base}/images/generations"),
            &body,
            &[],
            http::timeout(p),
            true,
        )
        .await?
    } else {
        let mut fields = vec![
            ("prompt", prompt.to_owned()),
            ("n", "1".into()),
            ("size", dims),
        ];
        if !model.is_empty() {
            fields.push(("model", model.clone()));
        }
        if official {
            fields.push(("quality", quality.into()));
        }
        let files: Vec<_> = inputs
            .iter()
            .enumerate()
            .map(|(n, d)| ("image[]", format!("picture-{n}.png"), d.as_slice()))
            .collect();
        let (body, kind) = http::multipart(&fields, &files)?;
        let raw = http::send(
            p,
            &format!("{base}/images/edits"),
            http::timeout(p),
            Some(charge),
            |c, u| {
                http::bearer(
                    p,
                    c.post(u)
                        .header("Content-Type", kind)
                        .header("Accept", "application/json")
                        .body(body),
                )
            },
        )
        .await?;
        http::parse(&raw)?
    };
    let item = found["data"]
        .as_array()
        .and_then(|d| d.first())
        .ok_or_else(|| invalid("The image service answered without a picture."))?;
    let cost = if official {
        openai_cost(&model, &found["usage"])
    } else {
        None
    };
    if item["b64_json"].as_str().is_some_and(|s| !s.is_empty()) {
        return Ok(vec![(decode(&item["b64_json"])?, cost)]);
    }
    let link = item["url"].as_str().unwrap_or_default();
    Ok(vec![(fetch_link(p, link).await?, cost)])
}
/// A picture the service returned by address. Only the service's own origin
/// is followed for the user's own server; an online service may use any
/// public HTTPS address (checked by `http`).
async fn fetch_link(p: &Pictures, link: &str) -> Result<Vec<u8>> {
    let allowed = url::Url::parse(link).is_ok_and(|u| {
        let same = url::Url::parse(&p.url).is_ok_and(|b| b.origin() == u.origin());
        if p.own_server {
            same
        } else {
            u.scheme() == "https" || same
        }
    });
    if !allowed {
        return Err(invalid("The image service answered without a picture."));
    }
    http::send(p, link, http::timeout(p), None, |c, u| c.get(u)).await
}

async fn google(
    p: &Pictures,
    charge: &mut Charge,
    prompt: &str,
    size: (u32, u32),
    inputs: &[Vec<u8>],
) -> Result<Made> {
    let model = if p.model.is_empty() {
        default(&DEFAULT_MODELS, "google").to_owned()
    } else {
        p.model.clone()
    };
    let mut parts = vec![json!({"text":prompt})];
    parts.extend(
        inputs
            .iter()
            .map(|d| json!({"inline_data":{"mime_type":http::mime(d),"data":STANDARD.encode(d)}})),
    );
    let body = json!({"contents":[{"parts":parts}],"generationConfig":{"responseModalities":["IMAGE"],
        "imageConfig":{"aspectRatio":aspect(size),"imageSize":if higher(p){"2K"}else{"1K"}}}});
    let url = format!(
        "{}/v1beta/models/{}:generateContent",
        p.url.trim_end_matches('/'),
        segment(&model)
    );
    let found = http::post_json(
        p,
        charge,
        &url,
        &body,
        &[("x-goog-api-key", &p.api_key)],
        http::timeout(p),
        false,
    )
    .await?;
    let candidates = found["candidates"].as_array().cloned().unwrap_or_default();
    for candidate in &candidates {
        for part in candidate["content"]["parts"]
            .as_array()
            .into_iter()
            .flatten()
        {
            let inline = part.get("inlineData").or_else(|| part.get("inline_data"));
            if let Some(data) = inline
                .map(|i| &i["data"])
                .filter(|d| d.as_str().is_some_and(|s| !s.is_empty()))
            {
                return Ok(vec![(
                    decode(data)?,
                    google_cost(&model, &found["usageMetadata"]),
                )]);
            }
        }
    }
    let reason = candidates.first().map_or(
        &found["promptFeedback"]["blockReason"],
        |c| &c["finishReason"],
    );
    Err(invalid(match reason.as_str() {
        Some(r) if !r.is_empty() => format!("Google did not make the picture ({r})."),
        _ => "Google did not make the picture.".into(),
    }))
}

async fn openrouter(
    p: &Pictures,
    charge: &mut Charge,
    prompt: &str,
    size: (u32, u32),
    inputs: &[Vec<u8>],
) -> Result<Made> {
    let model = if p.model.is_empty() {
        default(&DEFAULT_MODELS, "openrouter").to_owned()
    } else {
        p.model.clone()
    };
    let mut body = json!({"model":model,"prompt":prompt,"n":1,"aspect_ratio":aspect(size),
        "resolution":if higher(p){"2K"}else{"1K"},"quality":if higher(p){"high"}else{"medium"},
        "response_format":"b64_json","output_format":"png"});
    if !inputs.is_empty() {
        body["input_references"] = inputs
            .iter()
            .map(|d| json!({"type":"image_url","image_url":{"url":format!("data:{};base64,{}",http::mime(d),STANDARD.encode(d))}}))
            .collect();
    }
    let found = http::post_json(
        p,
        charge,
        &format!("{}/images", v1(&p.url)),
        &body,
        &[("X-Title", "Happy Bot")],
        http::timeout(p),
        true,
    )
    .await?;
    let item = found["data"]
        .as_array()
        .and_then(|d| d.first())
        .ok_or_else(|| invalid("OpenRouter answered without a picture."))?;
    let cost = found["usage"]["cost"].as_f64().filter(|v| *v >= 0.);
    let data = if item["b64_json"].as_str().is_some_and(|s| !s.is_empty()) {
        decode(&item["b64_json"])?
    } else {
        fetch_link(p, item["url"].as_str().unwrap_or_default()).await?
    };
    Ok(vec![(data, cost)])
}

async fn automatic(
    p: &Pictures,
    charge: &mut Charge,
    prompt: &str,
    size: (u32, u32),
    inputs: &[Vec<u8>],
) -> Result<Made> {
    let mut body = json!({"prompt":prompt,"width":size.0,"height":size.1,"steps":if higher(p){50}else{25},"n_iter":1});
    if !p.model.is_empty() {
        body["override_settings"] = json!({"sd_model_checkpoint":p.model});
    }
    let route = if let Some(first) = inputs.first() {
        body["init_images"] = json!([STANDARD.encode(first)]);
        body["denoising_strength"] = EDIT_STRENGTH.into();
        "img2img"
    } else {
        "txt2img"
    };
    let url = format!("{}/sdapi/v1/{route}", p.url.trim_end_matches('/'));
    let found = http::post_json(p, charge, &url, &body, &[], http::timeout(p), true).await?;
    let first = found["images"]
        .as_array()
        .and_then(|i| i.first())
        .ok_or_else(|| invalid("AUTOMATIC1111 answered without a picture."))?;
    Ok(vec![(decode(first)?, None)])
}

/// A size scaled to a local model's own picture size, in steps of 64 pixels.
pub(super) fn local_size((w, h): (u32, u32), side: u32) -> (u32, u32) {
    let scale = |v: u32| (((v as f64 * side as f64 / 1024.) / 64.).round() as u32 * 64).max(256);
    (scale(w), scale(h))
}
/// A prompt carrying stable-diffusion.cpp's own per-picture settings.
pub(super) fn local_steps(prompt: &str, steps: u64) -> String {
    format!(
        "{prompt}<sd_cpp_extra_args>{}</sd_cpp_extra_args>",
        json!({"sample_params":{"sample_steps":steps}})
    )
}

/// The picture(s) the service made, each with its exact cost or `None`.
pub(super) async fn make(
    p: &Pictures,
    charge: &mut Charge,
    prompt: &str,
    size: (u32, u32),
    inputs: &[Vec<u8>],
) -> Result<Made> {
    let mut prompt = prompt.to_owned();
    let mut size = size;
    if p.service == "local" {
        let doc = catalog::current();
        if let Some(model) = catalog::model(&doc, &p.model) {
            size = local_size(size, model["picture"].as_u64().unwrap_or(1024) as u32);
            let steps = model["steps"].as_u64().unwrap_or(1);
            if higher(p) && steps > 1 {
                prompt = local_steps(&prompt, steps * 2);
            }
            if !inputs.is_empty() && model["edits"] != true {
                return Err(invalid(format!(
                    "{} cannot change pictures, only make new ones. Choose a model that can (such as FLUX.2 [klein]) in the setup wizard's Image generation step.",
                    model["title"].as_str().unwrap_or("This model")
                )));
            }
        }
        managed::ensure(managed::PICTURES, &p.url)
            .await
            .map_err(|e| invalid(e.message))?;
    }
    match p.service.as_str() {
        "local" | "openai" => openai(p, charge, &prompt, size, inputs).await,
        "google" => google(p, charge, &prompt, size, inputs).await,
        "openrouter" => openrouter(p, charge, &prompt, size, inputs).await,
        "comfyui" => comfy::make(p, charge, &prompt, size, inputs).await,
        "automatic1111" => automatic(p, charge, &prompt, size, inputs).await,
        _ => Err(invalid("Choose an image service.")),
    }
}

/// Test the address and key without making a picture: `{"ok":true,"detail"}`.
pub(super) async fn check(p: &Pictures) -> Result {
    let base = p.url.trim_end_matches('/');
    if crate::session::network::endpoint(base).is_err() {
        return Err(invalid(
            "Type the service's address, such as http://127.0.0.1:1234.",
        ));
    }
    let quick = Duration::from_secs(20);
    let detail = match p.service.as_str() {
        "local" | "openai" => {
            if p.service == "local" {
                managed::ensure(managed::PICTURES, &p.url)
                    .await
                    .map_err(|e| invalid(e.message))?;
            }
            let found = http::get_json(p, &format!("{}/models", v1(base)), &[], quick).await?;
            let count = found["data"]
                .as_array()
                .map_or(0, |d| d.iter().filter(|i| i.is_object()).count());
            format!("{count} model(s) offered")
        }
        "google" => {
            let model = if p.model.is_empty() {
                default(&DEFAULT_MODELS, "google")
            } else {
                &p.model
            };
            let url = format!("{base}/v1beta/models/{}", segment(model));
            http::send(p, &url, quick, None, |c, u| {
                c.get(u).header("x-goog-api-key", &p.api_key)
            })
            .await?;
            model.to_owned()
        }
        "openrouter" => {
            let found = http::get_json(p, &format!("{}/key", v1(base)), &[], quick).await?;
            found["data"]["label"]
                .as_str()
                .filter(|s| !s.is_empty())
                .unwrap_or("key accepted")
                .to_owned()
        }
        "comfyui" => {
            http::get_json(p, &format!("{base}/system_stats"), &[], quick).await?;
            comfy::checkpoint(p).await?
        }
        _ => {
            let found =
                http::get_json(p, &format!("{base}/sdapi/v1/sd-models"), &[], quick).await?;
            format!("{} model(s)", found.as_array().map_or(0, Vec::len))
        }
    };
    Ok(json!({"ok":true,"detail":detail}))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn sizes_prompts_and_answers_are_shaped_like_the_reference() {
        assert_eq!(local_size((1536, 1024), 512), (768, 512));
        assert_eq!(local_size((1024, 1024), 768), (768, 768));
        assert_eq!(local_size((1024, 1536), 256), (256, 384));
        assert_eq!(
            local_steps("a fox", 8),
            r#"a fox<sd_cpp_extra_args>{"sample_params":{"sample_steps":8}}</sd_cpp_extra_args>"#
        );
        assert_eq!(segment("models/gemini 3"), "models%2Fgemini%203");
        assert_eq!(
            decode(&json!("data:image/png;base64,iVBORw0KGgo")).unwrap()[..4],
            *b"\x89PNG"
        );
        assert!(decode(&json!("")).is_err());
        assert!(openai_official("https://api.openai.com/v1"));
        assert!(!openai_official("http://127.0.0.1:1234/v1"));
        assert_eq!(v1("http://host:1/v1/"), "http://host:1/v1");
    }
}
