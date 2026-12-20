//! What a picture from an online service cost, counted from the reply's own
//! usage figures with the providers' published prices (reference
//! `picture_services.py` `_openai_cost` and `_google_cost`, checked on
//! 2026-11-29). An unknown model or a reply without usage gives `None`, and
//! a configured per-picture rate can supply the missing amount. Pure functions; the
//! amounts are US dollars.
use serde_json::Value;

/// USD per million tokens: text in, image in, image out, text out.
const OPENAI_RATES: [(&str, [f64; 4]); 4] = [
    ("gpt-image-2", [5.0, 8.0, 30.0, 0.0]),
    ("gpt-image-1.5", [5.0, 8.0, 32.0, 10.0]),
    ("chatgpt-image-latest", [5.0, 8.0, 32.0, 10.0]),
    ("gpt-image-1-mini", [2.0, 2.5, 8.0, 0.0]),
];
/// USD per million tokens: input, image out, text and thinking out.
const GOOGLE_RATES: [(&str, [f64; 3]); 4] = [
    ("gemini-nano-banana-2.1", [1.5, 30.0, 7.5]),
    ("gemini-3.1-flash-image", [0.5, 60.0, 3.0]),
    ("gemini-3.1-flash-lite-image", [0.25, 30.0, 1.5]),
    ("gemini-3-pro-image", [2.0, 120.0, 12.0]),
];

/// Split an aggregate count using the available breakdown. If the service
/// only supplies totals, keep the original text-in / image-out convention.
fn split(total: &Value, details: Option<&Value>, default_image: bool) -> Option<(f64, f64)> {
    let total = total.as_u64()?;
    let field = |name: &str| details.and_then(|d| d.get(name));
    if details.is_some_and(|d| !d.is_object()) {
        return None;
    }
    let (text, image) = match (field("text_tokens"), field("image_tokens")) {
        (Some(t), Some(i)) => (t.as_u64()?, i.as_u64()?),
        (Some(t), None) => {
            let text = t.as_u64()?;
            (text, total.checked_sub(text)?)
        }
        (None, Some(i)) => {
            let image = i.as_u64()?;
            (total.checked_sub(image)?, image)
        }
        (None, None) if default_image => (0, total),
        (None, None) => (total, 0),
    };
    (text.checked_add(image)? == total).then_some((text as f64, image as f64))
}

pub(super) fn openai_cost(model: &str, usage: &Value) -> Option<f64> {
    let rates = if model.starts_with("gpt-image-2") {
        OPENAI_RATES[0].1
    } else {
        OPENAI_RATES
            .iter()
            .find(|(n, _)| model == *n || model.starts_with(&format!("{n}-")))?
            .1
    };
    let (text_in, image_in) = split(
        &usage["input_tokens"],
        usage.get("input_tokens_details"),
        false,
    )?;
    let (text_out, image_out) = split(
        &usage["output_tokens"],
        usage.get("output_tokens_details"),
        true,
    )?;
    Some(
        (text_in * rates[0] + image_in * rates[1] + image_out * rates[2] + text_out * rates[3])
            / 1e6,
    )
}
pub(super) fn google_cost(model: &str, usage: &Value) -> Option<f64> {
    let rates = GOOGLE_RATES.iter().find(|(n, _)| *n == model)?.1;
    let count = |key: &str, alias: &str| usage.get(key).or_else(|| usage.get(alias))?.as_u64();
    let input = count("promptTokenCount", "prompt_token_count")?;
    let output = count("candidatesTokenCount", "candidates_token_count")?;
    let thinking = usage
        .get("thoughtsTokenCount")
        .or_else(|| usage.get("thoughts_token_count"))
        .map_or(Some(0), Value::as_u64)?;
    let details = usage
        .get("candidatesTokensDetails")
        .or_else(|| usage.get("candidates_tokens_details"));
    let mut image = 0u64;
    if output > 0 {
        let mut found = false;
        for part in details?.as_array()? {
            if part["modality"].as_str()?.eq_ignore_ascii_case("IMAGE") {
                let n = part
                    .get("tokenCount")
                    .or_else(|| part.get("token_count"))?
                    .as_u64()?;
                image = image.checked_add(n)?;
                found = true;
            }
        }
        if !found {
            return None;
        }
    }
    let text = output.checked_sub(image)?.checked_add(thinking)?;
    Some((input as f64 * rates[0] + image as f64 * rates[1] + text as f64 * rates[2]) / 1e6)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn missing_and_inconsistent_counts_are_not_a_zero_charge() {
        let openai = |usage| openai_cost("gpt-image-2", &usage);
        assert_eq!(openai(json!({})), None);
        assert_eq!(openai(json!({"input_tokens":1})), None);
        assert_eq!(
            openai(
                json!({"input_tokens":1,"output_tokens":3,"output_tokens_details":{"image_tokens":4}})
            ),
            None
        );
        assert_eq!(
            openai(json!({"input_tokens":0,"output_tokens":0})),
            Some(0.)
        );
        let google = |usage| google_cost("gemini-nano-banana-2.1", &usage);
        assert_eq!(google(json!({})), None);
        assert_eq!(
            google(json!({"promptTokenCount":20,"candidatesTokenCount":5})),
            None
        );
        assert_eq!(
            google(json!({"promptTokenCount":0,"candidatesTokenCount":0})),
            Some(0.)
        );
    }

    #[test]
    fn costs_follow_the_published_rates() {
        let usage = json!({"input_tokens":100,"output_tokens":4000,
            "input_tokens_details":{"text_tokens":100,"image_tokens":0},"output_tokens_details":{"image_tokens":4000}});
        let cost = openai_cost("gpt-image-2-2026-11-01", &usage).unwrap();
        assert!((cost - (100. * 5. + 4000. * 30.) / 1e6).abs() < 1e-12);
        assert!(openai_cost("dall-e-3", &usage).is_none());
        assert!(openai_cost("gpt-image-2", &Value::Null).is_none());
        let meta = json!({"promptTokenCount":10,"candidatesTokenCount":1300,"thoughtsTokenCount":50,
            "candidatesTokensDetails":[{"modality":"IMAGE","tokenCount":1290}]});
        let cost = google_cost("gemini-nano-banana-2.1", &meta).unwrap();
        assert!((cost - (10. * 1.5 + 1290. * 30. + 60. * 7.5) / 1e6).abs() < 1e-12);
    }
}
