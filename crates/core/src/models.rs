//! Derives picker order and privacy from validated model metadata for both HTTP reads.
//! Classification parses the literal authority without DNS. Ambiguous addresses are online.
//! Sorting stays stable when equivalent scores retain a user's configured order.
use crate::schema::{Config, Model, ToolRating};
use std::net::IpAddr;
impl Model {
    pub fn private(&self) -> bool {
        if self.own_server {
            return true;
        }
        let Some((scheme, tail)) = self.base_url.split_once("://") else {
            return false;
        };
        let authority = tail.split(['/', '?', '#']).next().unwrap_or("");
        if !matches!(scheme, "http" | "https")
            || authority.contains(['@', '%', '\\'])
            || authority.ends_with(':')
            || self.base_url.chars().any(|c| c.is_control())
        {
            return false;
        }
        let Ok(url) = url::Url::parse(&self.base_url) else {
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
    pub fn capped(&self) -> bool {
        self.priced() && self.monthly_cap.as_f64().is_some_and(|cap| cap > 0.)
    }
    pub fn priced(&self) -> bool {
        self.input_price.as_f64().unwrap_or_default() > 0.
            || self.output_price.as_f64().unwrap_or_default() > 0.
    }
    fn score(&self) -> (bool, bool, i32, f64, f64) {
        let p = &self.routing_profile;
        let tools = match p.tools.unwrap_or_default() {
            ToolRating::Verified => 0,
            ToolRating::Unknown => 1,
            ToolRating::Limited => 2,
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
        (
            !self.chat_router,
            p.answer_failed.unwrap_or_default(),
            tools,
            speed + cost,
            cost,
        )
    }
}
impl Config {
    pub fn ranked(&self) -> Vec<&str> {
        let mut names: Vec<_> = self
            .model_order
            .iter()
            .flatten()
            .map(String::as_str)
            .collect();
        if self.auto_rank_models {
            names.sort_by(|a, b| {
                self.models[*a]
                    .score()
                    .partial_cmp(&self.models[*b].score())
                    .expect("finite model score")
            });
        }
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
