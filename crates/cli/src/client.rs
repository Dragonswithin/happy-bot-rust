//! One authenticated call per invocation. Rediscover on every request so that a
//! restarted session can change its port and credential together.
use happy_bot_core::{SCHEMA, SessionState};
use happy_bot_platform::{self as platform, Discovery};
use serde_json::Value;
use std::{env, time::Duration};

pub type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

pub struct Client {
    agent: ureq::Agent,
    state: SessionState,
    bearer: String,
}

impl Client {
    pub fn discover(configured: Option<&str>) -> Result<Self> {
        let override_url = env::var("HAPPY_BOT_DAEMON_URL").ok();
        let url = configured.or(override_url.as_deref());
        let session = Discovery::read(&platform::runtime_root(), url)?;
        let agent = ureq::Agent::config_builder()
            .proxy(None)
            .max_redirects(0)
            .http_status_as_error(false)
            .timeout_global(Some(Duration::from_secs(6)))
            .build()
            .into();
        Ok(Self {
            agent,
            state: session.state,
            bearer: format!("Bearer {}", session.token),
        })
    }
    pub fn status(&self) -> Result<Value> {
        let reply = self
            .agent
            .get(format!("{}/health", self.state.base_url))
            .header("Authorization", &self.bearer)
            .call()?;
        let health = self.response(reply)?;
        if health["schema"] != SCHEMA
            || health["uid"] != self.state.uid
            || health["pid"] != self.state.pid
            || health["base_url"] != self.state.base_url
        {
            return Err("session identity changed".into());
        }
        Ok(health)
    }
    pub fn search(&self, text: &str, limit: usize) -> Result<Value> {
        let reply = self
            .agent
            .get(format!("{}/search", self.state.base_url))
            .header("Authorization", &self.bearer)
            .query("q", text)
            .query("limit", limit.to_string())
            .call()?;
        self.response(reply)
    }
    pub fn quick(&self, text: &str) -> Result<Value> {
        let route = if text.trim().is_empty() {
            "quick/recent"
        } else {
            "quick"
        };
        let reply = self
            .agent
            .get(format!("{}/{route}", self.state.base_url))
            .header("Authorization", &self.bearer)
            .query("q", text)
            .call()?;
        self.response(reply)
    }
    pub fn open(&self, location: &str, id: Option<&str>) -> Result<Value> {
        self.post("/open", serde_json::json!({"location":location,"id":id}))
    }
    pub fn activate(&self, action: &Value) -> Result<Value> {
        self.post("/quick/activate", serde_json::json!({"action":action}))
    }
    fn post(&self, path: &str, data: Value) -> Result<Value> {
        let reply = self
            .agent
            .post(format!("{}{path}", self.state.base_url))
            .header("Authorization", &self.bearer)
            .header("Content-Type", "application/json")
            .send(data.to_string())?;
        self.response(reply)
    }
    fn response(&self, mut reply: ureq::http::Response<ureq::Body>) -> Result<Value> {
        let pid = reply
            .headers()
            .get("x-happy-bot-pid")
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.parse::<u32>().ok());
        if pid != Some(self.state.pid) {
            return Err("daemon restarted or returned an invalid identity".into());
        }
        let bytes = reply
            .body_mut()
            .with_config()
            .limit(8 * 1024 * 1024)
            .read_to_vec()?;
        let data: Value = serde_json::from_slice(&bytes)?;
        if !reply.status().is_success() {
            return Err(data["error"]
                .as_str()
                .unwrap_or("session request failed")
                .to_owned()
                .into());
        }
        Ok(data)
    }
}
