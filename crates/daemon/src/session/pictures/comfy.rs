//! ComfyUI through its own API, as the reference `picture_services.py` asks
//! it: the default text-to-image graph on the checkpoint named in `model` (or
//! the first one ComfyUI lists), queued with `POST /prompt`, then followed on
//! `/history/<id>` once a second and fetched from `/view` when done. To change
//! a picture it is uploaded first (`/upload/image`) and encoded at
//! `EDIT_STRENGTH`. The graph suits Stable Diffusion 1.5 and SDXL checkpoints.
//! The wait is bounded by the service timeout; every request goes through
//! `http`.
use super::{
    http::{self, invalid},
    services::{Made, higher, segment},
};
use crate::session::{api::Result, store};
use happy_bot_core::schema::Pictures;
use serde_json::{Value, json};
use std::time::Duration;
use tokio::time::{Instant, sleep};

const EDIT_STRENGTH: f64 = 0.6;

/// The checkpoint to draw with: the configured one or ComfyUI's first.
pub(super) async fn checkpoint(p: &Pictures) -> Result<String> {
    if !p.model.is_empty() {
        return Ok(p.model.clone());
    }
    let url = format!(
        "{}/object_info/CheckpointLoaderSimple",
        p.url.trim_end_matches('/')
    );
    let found = http::get_json(p, &url, &[], Duration::from_secs(30)).await?;
    found["CheckpointLoaderSimple"]["input"]["required"]["ckpt_name"][0]
        .as_array()
        .and_then(|names| names.first())
        .and_then(Value::as_str)
        .map(str::to_owned)
        .ok_or_else(|| {
            invalid("ComfyUI has no checkpoint (model) to draw with. Add one to ComfyUI's models/checkpoints.")
        })
}
fn seed() -> u64 {
    let mut bytes = [0u8; 4];
    let _ = getrandom::fill(&mut bytes);
    (u32::from_be_bytes(bytes) & 0x7fff_ffff) as u64
}
pub(super) fn graph(
    checkpoint: &str,
    prompt: &str,
    size: (u32, u32),
    uploaded: &str,
    steps: u32,
) -> Value {
    let mut graph = json!({
        "1":{"class_type":"CheckpointLoaderSimple","inputs":{"ckpt_name":checkpoint}},
        "2":{"class_type":"CLIPTextEncode","inputs":{"text":prompt,"clip":["1",1]}},
        "3":{"class_type":"CLIPTextEncode","inputs":{"text":"blurry, low quality, deformed","clip":["1",1]}},
        "4":{"class_type":"EmptyLatentImage","inputs":{"width":size.0,"height":size.1,"batch_size":1}},
        "5":{"class_type":"KSampler","inputs":{"model":["1",0],"positive":["2",0],"negative":["3",0],
            "latent_image":["4",0],"seed":seed(),"steps":steps,"cfg":7.0,"sampler_name":"euler",
            "scheduler":"normal","denoise":1.0}},
        "6":{"class_type":"VAEDecode","inputs":{"samples":["5",0],"vae":["1",2]}},
        "7":{"class_type":"SaveImage","inputs":{"images":["6",0],"filename_prefix":"happy-bot"}},
    });
    if !uploaded.is_empty() {
        graph["8"] = json!({"class_type":"LoadImage","inputs":{"image":uploaded}});
        graph["9"] = json!({"class_type":"VAEEncode","inputs":{"pixels":["8",0],"vae":["1",2]}});
        graph["5"]["inputs"]["latent_image"] = json!(["9", 0]);
        graph["5"]["inputs"]["denoise"] = EDIT_STRENGTH.into();
        graph.as_object_mut().expect("graph").remove("4");
    }
    graph
}
pub(super) async fn make(
    p: &Pictures,
    charge: &mut crate::session::accounting::Charge,
    prompt: &str,
    size: (u32, u32),
    inputs: &[Vec<u8>],
) -> Result<Made> {
    let base = p.url.trim_end_matches('/');
    let mut uploaded = String::new();
    if let Some(first) = inputs.first() {
        let name = format!("happy-bot-{}.png", &store::random_id()?[..8]);
        let (body, kind) =
            http::multipart(&[("overwrite", "true".into())], &[("image", name, first)])?;
        let raw = http::send(
            p,
            &format!("{base}/upload/image"),
            Duration::from_secs(60),
            None,
            |c, u| http::bearer(p, c.post(u).header("Content-Type", kind).body(body)),
        )
        .await?;
        uploaded = http::parse(&raw)?["name"]
            .as_str()
            .unwrap_or_default()
            .to_owned();
        if uploaded.is_empty() {
            return Err(invalid("ComfyUI did not accept the picture to change."));
        }
    }
    let steps = if higher(p) { 50 } else { 25 };
    let graph = graph(&checkpoint(p).await?, prompt, size, &uploaded, steps);
    let queued = http::post_json(
        p,
        charge,
        &format!("{base}/prompt"),
        &json!({"prompt":graph,"client_id":"happy-bot"}),
        &[],
        Duration::from_secs(30),
        true,
    )
    .await?;
    let Some(job) = queued["prompt_id"].as_str().filter(|s| !s.is_empty()) else {
        let reason: String = queued["error"].to_string().chars().take(200).collect();
        return Err(invalid(format!(
            "ComfyUI did not queue the picture: {reason}"
        )));
    };
    let deadline = Instant::now() + http::timeout(p);
    while Instant::now() < deadline {
        let url = format!("{base}/history/{}", segment(job));
        let history = http::get_json(p, &url, &[], Duration::from_secs(30)).await?;
        let entry = &history[job];
        if let Some(outputs) = entry["outputs"].as_object().filter(|o| !o.is_empty()) {
            for output in outputs.values() {
                if let Some(image) = output["images"].as_array().and_then(|i| i.first()) {
                    let query = url::form_urlencoded::Serializer::new(String::new())
                        .append_pair("filename", image["filename"].as_str().unwrap_or_default())
                        .append_pair("subfolder", image["subfolder"].as_str().unwrap_or_default())
                        .append_pair("type", image["type"].as_str().unwrap_or("output"))
                        .finish();
                    let data = http::send(
                        p,
                        &format!("{base}/view?{query}"),
                        Duration::from_secs(60),
                        None,
                        |c, u| http::bearer(p, c.get(u)),
                    )
                    .await?;
                    return Ok(vec![(data, None)]);
                }
            }
            return Err(invalid("ComfyUI finished without a picture."));
        }
        if entry["status"]["status_str"] == "error" {
            return Err(invalid(
                "ComfyUI could not make the picture; see ComfyUI's log.",
            ));
        }
        sleep(Duration::from_secs(1)).await;
    }
    Err(invalid("ComfyUI did not finish the picture in time."))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn an_edit_replaces_the_empty_latent() {
        let fresh = graph("sd15.safetensors", "a fox", (1024, 1024), "", 25);
        assert_eq!(fresh["4"]["inputs"]["width"], 1024);
        assert_eq!(fresh["5"]["inputs"]["denoise"], 1.0);
        let edit = graph("sd15.safetensors", "a fox", (1024, 1024), "up.png", 50);
        assert!(edit.get("4").is_none());
        assert_eq!(edit["5"]["inputs"]["latent_image"], json!(["9", 0]));
        assert_eq!(edit["5"]["inputs"]["steps"], 50);
        assert!(edit["5"]["inputs"]["seed"].as_u64().unwrap() < 1 << 31);
    }
}
