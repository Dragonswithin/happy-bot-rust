//! What a picture from an online service cost, counted from the reply's own
//! usage figures with the providers' published prices (reference
//! `picture_services.py` `_openai_cost` and `_google_cost`, checked on
//! 2026-11-29). An unknown model or a reply without usage gives `None`, and
//! the user's own per-picture `price` is recorded instead. Pure functions; the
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

pub(super) fn openai_cost(model: &str, usage: &Value) -> Option<f64> {
    let rates = if model.starts_with("gpt-image-2") {
        OPENAI_RATES[0].1
    } else {
        OPENAI_RATES
            .iter()
            .find(|(n, _)| model == *n || model.starts_with(&format!("{n}-")))?
            .1
    };
    usage.as_object()?;
    let n = |v: &Value| v.as_f64().unwrap_or(0.);
    let din = &usage["input_tokens_details"];
    let dout = &usage["output_tokens_details"];
    let image_in = n(&din["image_tokens"]);
    let text_in = din
        .get("text_tokens")
        .map_or(n(&usage["input_tokens"]) - image_in, n);
    let image_out = dout
        .get("image_tokens")
        .map_or(n(&usage["output_tokens"]), n);
    let text_out = n(&dout["text_tokens"]);
    Some(
        (text_in * rates[0] + image_in * rates[1] + image_out * rates[2] + text_out * rates[3])
            / 1e6,
    )
}
pub(super) fn google_cost(model: &str, usage: &Value) -> Option<f64> {
    let rates = GOOGLE_RATES.iter().find(|(n, _)| *n == model)?.1;
    usage.as_object()?;
    let n = |v: &Value| v.as_f64().unwrap_or(0.);
    let details = usage
        .get("candidatesTokensDetails")
        .or_else(|| usage.get("candidates_tokens_details"));
    let image_out: f64 = details
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter(|d| {
            d["modality"]
                .as_str()
                .unwrap_or_default()
                .eq_ignore_ascii_case("IMAGE")
        })
        .map(|d| n(d.get("tokenCount").unwrap_or(&d["token_count"])))
        .sum();
    let text_out = n(&usage["candidatesTokenCount"]) - image_out + n(&usage["thoughtsTokenCount"]);
    Some(
        (n(&usage["promptTokenCount"]) * rates[0]
            + image_out * rates[1]
            + text_out.max(0.) * rates[2])
            / 1e6,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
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
