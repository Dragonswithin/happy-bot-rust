//! Which models answer a request and how each one works through it; ports
//! the reference `ask_stream._usable`, `_ordered_chain`, `_run_chain` and
//! `_attempt` with `agent_loop.run_turn`.
//!
//! [`usable`] takes the chosen model or the user's list and drops models
//! that Local Only or a monthly limit rules out, saying why. [`Turn::run`]
//! ranks the rest for this request's size and pictures, announces the
//! start, the skipped models and a busy local engine, then gives the request
//! to each model in turn:
//! - a model that is not the last holds an error from before it showed any
//!   work, and the next model answers instead;
//! - the chat router may delegate (`delegate_to_model`), and the chosen
//!   model continues with a handoff note;
//! - without a router, a `hand_over_long` model passes the request on after
//!   [`HAND_OVER_STEPS`] steps that still needed tools, and holds any error.
//!
//! Within one model's attempt, an empty reply is retried once with a
//! recovery hint (only a report of outcomes, without tools, once something
//! ran), then ends as `no_answer`. When the steps run out, one closing
//! request without tools asks for a report, and its failure is ignored.
//! Cancellation is handled by `assistant::serve`, which drains committed
//! writes and closes unanswered calls.
use super::{Turn, json};
use crate::session::{
    api::{Fault, Result},
    context, managed, tools,
};
use happy_bot_core::{
    Need, loopback,
    schema::{Config, Model},
};
use serde_json::Value;
use std::time::Duration;

/// Steps a hand-over model takes before passing the request on.
const HAND_OVER_STEPS: usize = 4;
const STEP_LIMIT_HINT: &str = "This request has used all the steps it is allowed, so no more tools can run. Tell the user in a few sentences what was done and what you found, from the tool results above, and say plainly what is not finished.";
const EMPTY_HINT: &str = "Your previous response contained no visible answer or tool call. Continue the user's request from the existing tool results. Call the next tool if needed, or answer with the facts you have.";
const SUMMARY_HINT: &str =
    "Report the outcomes in the existing tool results. Clearly identify any unfinished work.";
const NO_ANSWER: &str = "The model did not provide a final answer.";

/// The models that may answer, in the user's order, and why the others
/// were skipped (`ask_stream._usable` with the checks before it).
pub(super) fn usable(c: &Config, chosen: &str) -> Result<(Vec<String>, Vec<String>)> {
    if !chosen.is_empty() && !c.models.contains_key(chosen) {
        return Err(Fault::invalid(format!("There is no model named {chosen}.")));
    }
    let names = if chosen.is_empty() {
        c.model_order.clone().unwrap_or_default()
    } else {
        vec![chosen.to_owned()]
    };
    if names.is_empty() {
        return Err(Fault::new("not_configured", "No AI model is set up yet."));
    }
    let mut chain = vec![];
    let mut skipped = vec![];
    for name in names {
        let Some(m) = c.models.get(&name) else {
            continue;
        };
        if c.agent.local_only && !m.private() {
            skipped.push(format!("{name} (online, and local only is on)"));
        } else if let Err(e) = crate::session::accounting::check(&name, m) {
            if e.code == "busy" {
                // A live reservation can settle while the turn is prepared.
                // Check it again at dispatch, keeping the usual confirmation
                // before any fallback from a local model to a hosted one.
                chain.push(name);
            } else if e.code == "budget" {
                skipped.push(format!(
                    "{name} (it reached its monthly limit of {})",
                    m.monthly_cap
                ));
            } else {
                skipped.push(format!(
                    "{name} (monthly spending is unknown, so the limit cannot be checked)"
                ));
            }
        } else {
            chain.push(name);
        }
    }
    if chain.is_empty() {
        return Err(Fault::new(
            "not_configured",
            format!(
                "No AI in your list can answer: {}. Change this in the setup wizard's Chat step.",
                skipped.join("; ")
            ),
        ));
    }
    Ok((chain, skipped))
}

/// Whether a local llama.cpp-style service reports every slot busy
/// (`ask_stream.model_busy`); false when it cannot say.
async fn model_busy(base_url: &str) -> bool {
    let root = base_url.trim_end_matches('/');
    let root = root.strip_suffix("/v1").unwrap_or(root);
    let Ok(client) = reqwest::Client::builder()
        .timeout(Duration::from_secs(1))
        .no_proxy()
        .build()
    else {
        return false;
    };
    let Ok(response) = client.get(format!("{root}/slots")).send().await else {
        return false;
    };
    let Ok(body) = response.bytes().await else {
        return false;
    };
    let slots = serde_json::from_slice::<Value>(&body[..body.len().min(200_000)]);
    slots
        .ok()
        .and_then(|v| v.as_array().cloned())
        .is_some_and(|slots| !slots.is_empty() && slots.iter().all(|s| s["is_processing"] == true))
}

/// Whether `base_url` is Happy Bot's own engine (`local_chat.serves`).
fn own_engine(base_url: &str) -> bool {
    let Some((address, _)) = managed::chat() else {
        return false;
    };
    let root = base_url.trim_end_matches('/');
    root.strip_suffix("/v1").unwrap_or(root) == address
}

/// Why a model stopped before finishing, so the next one continues.
enum Held {
    Error(Fault),
    Delegate(String),
    HandOver,
}

impl Turn {
    pub(super) async fn run(
        &mut self,
        config: &Config,
        mut chain: Vec<String>,
        skipped: Vec<String>,
    ) -> Result<Value> {
        let unavailable = || {
            Fault::new(
                "conflict",
                "The selected model is no longer available. Please try again.",
            )
        };
        self.connected = tools::Connected::load(&self.session, self.dry).await;
        if chain.len() > 1 && config.auto_rank_models {
            let first = config.models.get(&chain[0]).ok_or_else(unavailable)?;
            let mut specs = tools::registry(config, first, self.buttons, self.dry, &[]);
            self.connected.extend(&mut specs);
            let need = Need {
                tools: true,
                vision: self.files.help_image.is_some() || !self.files.images.is_empty(),
                input_tokens: context::input_estimate(config, &self.chat, &specs, &self.files),
            };
            let names = chain.iter().map(String::as_str).collect();
            chain = config
                .rank(names, need)
                .into_iter()
                .map(str::to_owned)
                .collect();
        }
        let router = if self.chat.model.is_empty() {
            config.chat_router().map(str::to_owned)
        } else {
            None
        };
        let first = chain.first().cloned().ok_or_else(unavailable)?;
        let selected = config.models.get(&first).ok_or_else(unavailable)?;
        let candidates = if router.as_deref() == Some(first.as_str()) {
            chain[1..].to_vec()
        } else {
            vec![]
        };
        let mut specs = tools::registry(config, selected, self.buttons, self.dry, &candidates);
        self.connected.extend(&mut specs);
        // The question comes along for a client that joins somebody else's turn.
        let message = self.chat.messages.last().map(|m| &m["text"]);
        self.emit(json!({"type":"start","message":message,"conversation_id":self.chat.id,"title":self.chat.title,"created":self.chat.created,"model":first,"tools":specs.iter().map(|s|&s["name"]).collect::<Vec<_>>(),"warnings":self.connected.warnings})).await?;
        for reason in &skipped {
            self.emit(json!({"type":"notice","message":format!("Skipped {reason}.")}))
                .await?;
        }
        let base = &selected.base_url;
        if loopback(base) && model_busy(base).await {
            self.emit(json!({"type":"notice","message":"The model is busy with another program; your request will start when it is free."})).await?;
        }
        let mut private_turn = self.chat.model.is_empty() && selected.private();
        let mut delegated_from = None;
        while !chain.is_empty() {
            let name = chain.remove(0);
            let m = config.models.get(&name).ok_or_else(unavailable)?;
            // A timeout, capability mismatch or routing tool must not silently
            // move a private transcript or its attachments to a hosted model.
            if private_turn && !m.private() {
                let request = json!({"name":"switch_to_hosted_model","id":crate::session::store::random_id()?,
                    "arguments":{"model":name,"attachments":self.files.previews.len()}});
                let detail = format!(
                    "Send this conversation and its attachments to {name}, a hosted model? Usage charges may apply."
                );
                crate::session::permissions::check(self, &request, "change", &detail, true).await?;
            }
            private_turn = m.private();
            let last = chain.is_empty();
            let candidates = if router.as_deref() == Some(name.as_str()) {
                chain.clone()
            } else {
                vec![]
            };
            let hand_over = router.is_none() && m.hand_over_long && !last;
            self.delegated_from = delegated_from.take();
            let held = match self
                .attempt(&name, m, &candidates, !last, hand_over)
                .await?
            {
                Ok(done) => return Ok(done),
                Err(held) => held,
            };
            if let Held::Delegate(target) = &held {
                chain.sort_by_key(|n| n != target);
            }
            let following = chain.first().cloned().ok_or_else(unavailable)?;
            let message = match held {
                Held::Delegate(_) => {
                    delegated_from = Some(name.clone());
                    format!("{name} chose {following} to continue this request.")
                }
                Held::Error(e) => format!(
                    "{name} did not answer ({}); {following} is answering instead.",
                    e.message
                ),
                Held::HandOver => format!(
                    "{name} handed this to {following} after {HAND_OVER_STEPS} steps that still needed tools."
                ),
            };
            self.emit(json!({"type":"notice","next_model":following,"message":message}))
                .await?;
        }
        Err(Fault::new("not_configured", "No AI model is set up yet."))
    }

    /// One model's work on the request (`ask_stream._attempt` with
    /// `agent_loop.run_turn`): `Ok(done)` ends the turn, `Err(held)` lets
    /// the next model continue.
    async fn attempt(
        &mut self,
        name: &str,
        m: &Model,
        candidates: &[String],
        hold_first_error: bool,
        hand_over: bool,
    ) -> Result<std::result::Result<Value, Held>> {
        let settings = self.session.settings();
        let config = &settings.value;
        self.model = name.to_owned();
        self.router = !candidates.is_empty();
        self.answered = false;
        self.asked_for_answer = false;
        self.progressed = false;
        self.redact = !m.private();
        let mut specs = tools::registry(config, m, self.buttons, self.dry, candidates);
        self.connected.extend(&mut specs);
        let max_steps = if hand_over {
            HAND_OVER_STEPS
        } else {
            config.agent.max_steps.max(0) as usize
        };
        let mut hint = "";
        let mut retried_empty = false;
        let mut summary_only = false;
        for step in 0..max_steps {
            let offered: &[Value] = if summary_only { &[] } else { &specs };
            let reply = match self.request(m, offered, hint, None).await {
                Ok(reply) => reply,
                Err(e) if matches!(e.code, "cancelled" | "conflict") => return Err(e),
                Err(e) if hand_over || hold_first_error && !self.progressed => {
                    return Ok(Err(Held::Error(e)));
                }
                Err(e) => return Err(self.stuck(m, e)),
            };
            hint = "";
            let text = reply.message["text"]
                .as_str()
                .unwrap_or_default()
                .to_owned();
            let calls = reply.message["tool_calls"]
                .as_array()
                .cloned()
                .unwrap_or_default();
            if text.trim().is_empty() && calls.is_empty() || summary_only && !calls.is_empty() {
                let recoverable = matches!(
                    reply.stop.as_str(),
                    "" | "stop" | "end_turn" | "length" | "max_output_tokens"
                );
                if !retried_empty && recoverable && step + 1 < max_steps {
                    retried_empty = true;
                    hint = EMPTY_HINT;
                    if !self.actions.is_empty() || !self.succeeded.is_empty() {
                        // A tool may already have made changes: ask only for a report.
                        summary_only = true;
                        hint = SUMMARY_HINT;
                    }
                    continue;
                }
                self.chat
                    .messages
                    .push(json!({"role":"assistant","text":NO_ANSWER}));
                self.emit(json!({"type":"text_delta","text":NO_ANSWER}))
                    .await?;
                return Ok(Ok(self.done("no_answer")));
            }
            self.chat.messages.push(reply.message);
            self.answered |= !text.trim().is_empty();
            if reply.truncated {
                return Ok(Ok(self.incomplete(&reply.stop)));
            }
            if calls.is_empty() {
                return Ok(Ok(self.done("answered")));
            }
            match tools::dispatch(self, &specs, &calls).await? {
                super::Next::Finish(stop) => return Ok(Ok(self.done(stop))),
                super::Next::Delegate(target) => return Ok(Err(Held::Delegate(target))),
                super::Next::Continue => (),
            }
        }
        if hand_over {
            return Ok(Err(Held::HandOver));
        }
        // The steps are used up: ask once more, without tools, for a report.
        if let Ok(reply) = self.request(m, &[], "", Some(STEP_LIMIT_HINT)).await
            && reply.message["text"]
                .as_str()
                .is_some_and(|t| !t.trim().is_empty())
        {
            self.chat
                .messages
                .push(json!({"role":"assistant","text":reply.message["text"]}));
            if reply.truncated {
                return Ok(Ok(self.incomplete(&reply.stop)));
            }
        }
        Ok(Ok(self.done("step_limit")))
    }

    fn incomplete(&self, reason: &str) -> Value {
        let mut done = self.done(reason);
        done["incomplete"] = true.into();
        done["message"] = match reason {
            "length" | "max_tokens" | "max_output_tokens" => {
                "The reply reached the model’s output limit. Ask it to continue."
            }
            "content_filter" => "The provider stopped this reply with a content filter.",
            _ => "The provider stopped before the reply was complete.",
        }
        .into();
        done
    }

    /// An error from Happy Bot's own engine that says it got stuck becomes
    /// `local_engine_stuck`, keeping the engine's words (`super::error`).
    fn stuck(&self, m: &Model, e: Fault) -> Fault {
        if own_engine(&m.base_url) && e.message.to_lowercase().contains("token repeat limit") {
            Fault::new("local_engine_stuck", e.message)
        } else {
            e
        }
    }
}
