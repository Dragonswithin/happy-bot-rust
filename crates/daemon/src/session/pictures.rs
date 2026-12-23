//! Picture making: the `/pictures` routes and the `make_picture` tool, ported
//! from the reference `picture_routes.py`, `pictures.py` and
//! `tools/picture_tools.py`.
//!
//! Setting up (the setup wizard's `PictureSetup.qml`):
//! - `GET /pictures`: the `pictures` settings without the key (`has_key`),
//!   this month's cost (`spent`), what this computer can run (`local`), the
//!   local setup's progress (`setup`), the recommended values and the online
//!   services' default addresses and models.
//! - `POST /pictures/check` and `/pictures/test` try the service fields laid
//!   over the saved settings (a null key reuses the saved one for the same
//!   origin) without saving; a test makes one picture.
//! - `POST /pictures` saves: a service change is checked first, `enabled:
//!   false` turns picture making off, and each option alone changes only
//!   itself. "Make a picture" on the start screen follows `enabled`. The
//!   section's validation and trial rules live in `settings.rs`.
//! - `POST`/`GET /pictures/local` and `/pictures/local/remove`: `setup.rs`.
//!
//! Using pictures (`MakePicture.qml`, `PicturesCard.qml`): `/pictures/make`
//! (`making.rs`), `/pictures/session`, `/pictures/delete`, `/pictures/save`,
//! `/pictures/copy` (`wl-copy`) and `/pictures/wallpaper` (saved, then set
//! through `wallpapers::apply_image`, so it can be undone).
//!
//! Services are asked through `services.rs` (`http.rs` for transport,
//! `comfy.rs`, `costs.rs`); pictures are kept by `kept.rs` and grouped by
//! `sessions.rs`. The reviewed model list is `catalog.rs`, and the managed
//! unit's format is `unit.rs`, which `managed::ensure` also uses. The weekly
//! move to a newer pinned generator build is `updates.rs`, whose
//! `update_loop` the daemon spawns at start.
//!
//! Every failure is `{"ok":false,"error","code":"invalid"}` with status 400,
//! as in the reference. Settings writes go through `Profile::change`, which
//! keeps the key private on disk. Blocking file work runs on the blocking
//! pool; service calls are async.
mod catalog;
mod comfy;
mod costs;
mod http;
pub(super) mod kept;
mod local;
pub(super) mod making;
mod services;
pub(super) mod sessions;
mod settings;
mod setup;
pub(super) mod unit;
mod updates;

pub(super) use updates::{JOB as UPDATE_JOB, update_loop};

use super::{
    Session,
    api::{self, Fault, Input, Result},
    process, wallpapers,
};
use happy_bot_core::schema::{Config, Pictures};
use serde_json::{Map, Value, json};
use settings::show_start_button;
use settings::{SERVICE_FIELDS, SERVICES, trial, view};
use std::sync::Arc;

pub(super) const MAX_EDIT_INPUTS: usize = 4;

fn invalid(e: Fault) -> Fault {
    Fault::invalid(e.message)
}
async fn status(s: &Arc<Session>) -> Result {
    let config = s.settings().value.clone();
    let doc = catalog::refresh(config.agent.local_only).await;
    let mut v = view(&config);
    v["ok"] = true.into();
    v["local"] = local::readiness(&config, &doc).await?;
    v["setup"] = setup::status(s);
    v["recommended"] = json!({"quality":"standard","avoid_text":true,"detailed_prompts":true});
    let mut offered = Map::new();
    for name in SERVICES {
        offered.insert(
            name.into(),
            json!({"url":services::default(&services::DEFAULT_URLS, name),
            "model":services::default(&services::DEFAULT_MODELS, name)}),
        );
    }
    v["services"] = offered.into();
    Ok(v)
}
async fn save(s: &Arc<Session>, body: &Value) -> Result {
    let saved = s.settings().value.pictures.clone();
    let changed = if body["enabled"] == false {
        Pictures {
            enabled: false,
            ..saved.clone()
        }
    } else if SERVICE_FIELDS.iter().any(|k| body.get(*k).is_some()) {
        let next = trial(&saved, body)?;
        services::check(&next).await.map_err(invalid)?;
        next
    } else {
        saved.clone()
    };
    let stored = settings::stored(&settings::with_options(&changed, body)?)?;
    let session = s.clone();
    api::blocking(move || {
        session.profile().change(|doc| {
            doc["pictures"] = stored;
            Ok(())
        })?;
        show_start_button(&session)
    })
    .await
    .map_err(invalid)?;
    status(s).await
}
fn edits(body: &Value) -> Result<Vec<String>> {
    match body.get("edit") {
        None | Some(Value::Null) => Ok(vec![]),
        Some(Value::Array(items)) if items.iter().all(Value::is_string) => Ok(items
            .iter()
            .filter_map(|i| i.as_str().map(str::to_owned))
            .collect()),
        _ => Err(Fault::invalid("edit must be a list of pictures")),
    }
}
/// `/pictures*` routes; see the module documentation.
pub(super) async fn route(s: Arc<Session>, r: &Input) -> Result {
    let body = &r.body;
    let id = r.arg("id").to_owned();
    let overrides = s.settings().value.folders.clone();
    match (r.method.as_str(), r.path.as_str()) {
        ("GET", "/pictures") => status(&s).await,
        ("POST", "/pictures") => save(&s, body).await,
        ("POST", "/pictures/check") => {
            let next = trial(&s.settings().value.pictures, body)?;
            services::check(&next).await.map_err(invalid)
        }
        ("POST", "/pictures/test") => {
            let mut config = s.settings().value.clone();
            let mut proposed = trial(&config.pictures, body)?;
            let saved = &config.pictures;
            // A sample may use a tighter limit. Raising an existing limit
            // on the same account requires saving the change first.
            if saved.monthly_cap > 0.
                && making::ledger_name(saved) == making::ledger_name(&proposed)
                && (proposed.monthly_cap <= 0. || proposed.monthly_cap > saved.monthly_cap)
            {
                proposed.monthly_cap = saved.monthly_cap;
            }
            config.pictures = proposed;
            let made =
                making::generate(&s, &config, setup::TEST_PROMPT, "square", &[], false, false)
                    .await
                    .map_err(invalid)?;
            Ok(json!({"ok":true,"pictures":made}))
        }
        ("POST", "/pictures/local") => {
            let model = body["model"].as_str().unwrap_or_default().to_owned();
            let mut v = setup::start(s, model, body["test"] != false)
                .await
                .map_err(invalid)?;
            v["ok"] = true.into();
            Ok(v)
        }
        ("GET", "/pictures/local") => {
            let mut v = setup::status(&s);
            v["ok"] = true.into();
            Ok(v)
        }
        ("POST", "/pictures/local/remove") => {
            setup::remove(&s, body["delete_downloads"] == true)
                .await
                .map_err(invalid)?;
            if s.settings().value.pictures.service == "local" {
                let session = s.clone();
                api::blocking(move || {
                    session.profile().change(|doc| {
                        doc["pictures"]["enabled"] = false.into();
                        Ok(())
                    })?;
                    show_start_button(&session)
                })
                .await
                .map_err(invalid)?;
            }
            status(&s).await
        }
        ("POST", "/pictures/make") => {
            let edit = edits(body)?;
            if !s.settings().value.pictures.enabled {
                return Err(Fault::invalid(
                    "Picture making is not set up. Set it up in the setup wizard's Image generation step.",
                ));
            }
            let size = body["size"]
                .as_str()
                .filter(|v| !v.is_empty())
                .unwrap_or("square")
                .to_owned();
            let mut v = making::start(
                s,
                body["prompt"].as_str().unwrap_or_default().to_owned(),
                size,
                edit.into_iter().take(MAX_EDIT_INPUTS).collect(),
                body["session"].as_str().unwrap_or_default().to_owned(),
                body["as_written"] == true,
            )?;
            v["ok"] = true.into();
            Ok(v)
        }
        ("GET", "/pictures/make") => {
            let mut v = making::status();
            v["ok"] = true.into();
            Ok(v)
        }
        ("GET", "/pictures/session") => api::blocking(move || {
            let mut v = sessions::shown(&id)
                .ok_or_else(|| Fault::invalid("Those pictures are no longer kept."))?;
            v["ok"] = true.into();
            Ok(v)
        })
        .await
        .map_err(invalid),
        ("POST", "/pictures/delete") => {
            let session = body["session"].as_str().unwrap_or_default().to_owned();
            api::blocking(move || {
                kept::picture(&id)?;
                sessions::remove_picture(&session, &id)
            })
            .await
            .map_err(invalid)?;
            Ok(api::ok())
        }
        ("POST", "/pictures/save") => api::blocking(move || kept::save(&id, &overrides))
            .await
            .map(|path| json!({"ok":true,"path":path}))
            .map_err(invalid),
        ("POST", "/pictures/copy") => copy(&id).await.map(|()| api::ok()).map_err(invalid),
        ("POST", "/pictures/wallpaper") => {
            let path = api::blocking(move || kept::save(&id, &overrides))
                .await
                .map_err(invalid)?;
            wallpapers::apply_image(&path.to_string_lossy())
                .await
                .map_err(invalid)?;
            Ok(json!({"ok":true,"path":path}))
        }
        _ => Err(Fault::new("unknown", "unknown endpoint")),
    }
}
async fn copy(id: &str) -> Result<()> {
    let record = kept::picture(id)?;
    let file = std::path::PathBuf::from(record["file"].as_str().unwrap_or_default());
    if super::platform::files::program("wl-copy").is_none() {
        return Err(Fault::invalid(
            "Copying a picture needs wl-copy (from wl-clipboard).",
        ));
    }
    let data = tokio::fs::read(&file)
        .await
        .map_err(|_| Fault::invalid(kept::GONE))?;
    let out = process::run(
        process::command("wl-copy")?.args(["--type", kept::mime(&file)]),
        &data,
        64 * 1024,
        10,
    )
    .await?;
    if !out.success {
        return Err(Fault::invalid("wl-copy could not copy the picture."));
    }
    Ok(())
}

pub(super) fn working() -> bool {
    making::status()["state"] == "working"
}

/// Whether the chat is offered `make_picture` now: picture making is on, and
/// an online service is not blocked by Local Only.
pub(super) fn offered(c: &Config) -> bool {
    c.pictures.enabled && !(c.agent.local_only && !c.pictures.own_server)
}
/// The tool's description for the current settings.
pub(super) fn description(c: &Config) -> String {
    let p = &c.pictures;
    let guidance = if p.detailed_prompts {
        "Write a clear, detailed prompt in English: subject, setting, style, colours, lighting, composition. "
    } else {
        "Use the user's own description as the prompt. "
    };
    let rules = if p.family_safe {
        " Family-safe pictures are on: do not make sexual, nude, gory or graphically violent pictures; say so instead."
    } else {
        ""
    };
    let cost = if p.own_server {
        ""
    } else {
        " Each picture from this service costs money, so make one at a time unless asked for more."
    };
    format!(
        "Make a picture from a description, or change existing pictures (edit). {guidance}The user sees the picture under your answer; describe it briefly rather than repeating the prompt.{rules}{cost}"
    )
}
/// Run `make_picture`: the result text the model reads and the card shown.
pub(super) async fn tool(s: &Session, args: &Value, temporary: bool) -> Result<(String, Value)> {
    let prompt = args["prompt"].as_str().unwrap_or_default().trim();
    if prompt.is_empty() {
        return Err(Fault::invalid("Describe the picture to make."));
    }
    let size = args["size"]
        .as_str()
        .filter(|v| !v.is_empty())
        .unwrap_or("square");
    if making::dimensions(size).is_none() {
        return Err(Fault::invalid("size must be one of square, wide, tall"));
    }
    let edit = match args.get("edit") {
        None | Some(Value::Null) => vec![],
        Some(Value::Array(items))
            if items.len() <= MAX_EDIT_INPUTS && items.iter().all(Value::is_string) =>
        {
            items
                .iter()
                .filter_map(|i| i.as_str().map(str::to_owned))
                .collect()
        }
        _ => {
            return Err(Fault::invalid(format!(
                "edit must list at most {MAX_EDIT_INPUTS} picture ids or picture file paths"
            )));
        }
    };
    let mut config = s.settings().value.clone();
    if temporary {
        config.history_days = 0;
    }
    let made = making::generate(
        s,
        &config,
        prompt,
        size,
        &edit,
        false,
        args["lettering"] == true,
    )
    .await?;
    let text = json!({"pictures":made.iter().map(|m| json!({"id":m["id"],"cost":m["cost"]})).collect::<Vec<_>>(),
        "note":"The user sees the picture under your answer. To change it, call make_picture again with its id in edit."});
    let shown: Vec<Value> = made
        .iter()
        .map(|m| json!({"id":m["id"],"file":m["file"],"prompt":m["prompt"],"cost":m["cost"],"service":m["service"],"model":m["model"]}))
        .collect();
    Ok((
        text.to_string(),
        json!({"kind":"pictures","pictures":shown}),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn the_tool_follows_the_settings() {
        let mut c = Config {
            pictures: Pictures {
                own_server: false,
                ..Default::default()
            },
            ..Default::default()
        };
        assert!(description(&c).contains("costs money"));
        assert!(description(&c).contains("Family-safe pictures are on"));
        assert!(!offered(&c));
        c.pictures.enabled = true;
        assert!(offered(&c));
        c.agent.local_only = true;
        assert!(!offered(&c));
        c.pictures.own_server = true;
        assert!(offered(&c));
    }
}
