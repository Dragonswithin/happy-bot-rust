//! Derives model order and privacy from validated model metadata: the picker
//! order, and the order a chat, a rewrite or a Help screenshot tries models
//! (`model_routing.ranked_names`, with the chat router, picture results and
//! context fit). Classification parses the literal authority without DNS.
//! Ambiguous addresses are online. Sorting stays stable when equivalent
//! scores retain a user's configured order.
use crate::schema::{Config, Model, ToolRating};
use std::net::IpAddr;
pub fn loopback(address: &str) -> bool {
    let Some((scheme, tail)) = address.split_once("://") else {
        return false;
    };
    let authority = tail.split(['/', '?', '#']).next().unwrap_or("");
    if !matches!(scheme, "http" | "https")
        || authority.contains(['@', '%', '\\'])
        || authority.ends_with(':')
        || address.chars().any(|c| c.is_control())
    {
        return false;
    }
    let Ok(url) = url::Url::parse(address) else {
        return false;
    };
    if url.port() == Some(0) {
        return false;
    }
    // Parse the literal host: WHATWG normalization accepts shortened IPv4 forms
    // that Python's ipaddress rejects.
    let host = if let Some(v) = authority.strip_prefix('[') {
        v.split(']').next().unwrap_or("")
    } else {
        authority.split(':').next().unwrap_or("")
    };
    host.eq_ignore_ascii_case("localhost")
        || host.parse::<IpAddr>().is_ok_and(|ip| ip.is_loopback())
}
impl Model {
    pub fn private(&self) -> bool {
        self.own_server || loopback(&self.base_url)
    }
    pub fn capped(&self) -> bool {
        self.priced() && self.monthly_cap.as_f64().is_some_and(|cap| cap > 0.)
    }
    pub fn priced(&self) -> bool {
        [
            Some(&self.input_price),
            Some(&self.output_price),
            self.cache_read_price.as_ref(),
            self.cache_write_price.as_ref(),
        ]
        .into_iter()
        .flatten()
        .any(|price| price.as_f64().is_some_and(|value| value > 0.))
    }
    /// The tool, speed and cost parts of the reference ranking key
    /// (`model_routing.ranked_names`).
    fn score(&self, tools: bool) -> (i32, f64, f64) {
        let p = &self.routing_profile;
        let tool_rank = if tools {
            match p.tools.unwrap_or_default() {
                ToolRating::Verified => 0,
                ToolRating::Unknown => 1,
                ToolRating::Limited => 2,
            }
        } else {
            0
        };
        let ms = p.reply_ms.unwrap_or_default() as f64;
        let speed = if ms > 0. { ms / (ms + 1000.) } else { 1. };
        let price = (4. * self.input_price.as_f64().unwrap_or_default()
            + self.output_price.as_f64().unwrap_or_default())
            / 5.;
        let cost = if price > 0. || self.free_to_use || self.private() {
            price / (1. + price)
        } else {
            1.
        };
        (tool_rank, speed + cost, cost)
    }
}
/// What a ranking is for (`model_routing.ranked_names` arguments).
#[derive(Clone, Copy)]
pub struct Need {
    /// The request offers tools: tool support counts, and the chat router
    /// goes first.
    pub tools: bool,
    /// The request carries a picture: picture results count, and the router
    /// goes first only with vision.
    pub vision: bool,
    /// Estimated input tokens; models whose window is smaller go last.
    pub input_tokens: u64,
}
impl Default for Need {
    fn default() -> Self {
        Self {
            tools: true,
            vision: false,
            input_tokens: 0,
        }
    }
}
impl Config {
    /// The model that starts chats and may delegate them, while models are
    /// ranked automatically (`model_routing.chat_router`).
    pub fn chat_router(&self) -> Option<&str> {
        if !self.auto_rank_models {
            return None;
        }
        self.models
            .iter()
            .find(|(_, m)| m.chat_router)
            .map(|(name, _)| name.as_str())
    }
    /// The user's model list in the order a chat tries it.
    pub fn ranked(&self) -> Vec<&str> {
        let names = self
            .model_order
            .iter()
            .flatten()
            .map(String::as_str)
            .collect();
        self.rank(names, Need::default())
    }
    /// `names` in the order to try them for `need`; ties keep the given
    /// order (`model_routing.ranked_names`).
    pub fn rank<'a>(&'a self, mut names: Vec<&'a str>, need: Need) -> Vec<&'a str> {
        if !self.auto_rank_models {
            return names;
        }
        let window = |name: &str| self.models[name].context_window.max(0) as u64;
        let compare_capacity = names.iter().any(|n| {
            let w = window(n);
            0 < w && w < need.input_tokens
        });
        let router = if need.tools { self.chat_router() } else { None };
        let key = |name: &str| {
            let m = &self.models[name];
            let profile = &m.routing_profile;
            let w = window(name);
            let fit = if compare_capacity && w < need.input_tokens {
                if w > 0 { 2 } else { 1 }
            } else {
                0
            };
            let picture = if need.vision {
                match profile.picture.as_deref().unwrap_or("skip") {
                    "pass" => 0,
                    "warn" => 2,
                    "fail" => 3,
                    _ => 1,
                }
            } else {
                0
            };
            let starts_chat = router == Some(name) && (!need.vision || m.vision);
            let (tools, speed, cost) = m.score(need.tools);
            (
                !starts_chat,
                profile.answer_failed.unwrap_or_default(),
                picture,
                fit,
                tools,
                speed,
                cost,
            )
        };
        names.sort_by(|a, b| key(a).partial_cmp(&key(b)).expect("finite model score"));
        names
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn privacy_classification_does_not_resolve_hostnames() {
        for (url, expected) in [
            ("http://localhost/v1", true),
            ("http://[::1]:9000", true),
            ("https://127.2.3.4", true),
            ("http://localhost:65536", false),
            ("http://localhost:invalid", false),
            ("http://user@localhost", false),
            ("http://localhost.example", false),
            ("http://192.168.1.1", false),
            ("http://127.1", false),
        ] {
            assert_eq!(
                Model {
                    base_url: url.into(),
                    ..Default::default()
                }
                .private(),
                expected,
                "{url}"
            );
        }
        assert!(
            Model {
                own_server: true,
                ..Default::default()
            }
            .private()
        );
    }
}
