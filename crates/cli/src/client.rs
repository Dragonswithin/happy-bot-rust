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
    pub fn endpoint(&self) -> &str {
        &self.state.base_url
    }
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
    fn verify(&self, reply: &ureq::http::Response<ureq::Body>) -> Result<()> {
        let pid = reply
            .headers()
            .get("x-happy-bot-pid")
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.parse::<u32>().ok());
        if pid != Some(self.state.pid) {
            return Err("daemon restarted or returned an invalid identity".into());
        }
        Ok(())
    }
    fn response(&self, mut reply: ureq::http::Response<ureq::Body>) -> Result<Value> {
        self.verify(&reply)?;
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

fn interactive_agent(stream: bool) -> ureq::Agent {
    ureq::Agent::config_builder()
        .proxy(None)
        .max_redirects(0)
        .http_status_as_error(false)
        .timeout_connect(Some(Duration::from_secs(4)))
        .timeout_per_read(Some(Duration::from_secs(360)))
        .timeout_global((!stream).then_some(Duration::from_secs(330)))
        .build()
        .into()
}
fn route(path: &str) -> Result<()> {
    let name = path.split('?').next().unwrap_or_default();
    if name.len() < 2
        || !name.starts_with('/')
        || name.contains("//")
        || !name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'/' | b'-' | b'_'))
        || path.len() > 131072
        || path.contains(['#', '\\'])
        || path.chars().any(char::is_control)
    {
        return Err("invalid session route".into());
    }
    Ok(())
}
impl Client {
    /// The UI can only issue absolute paths on the discovered session. It
    /// never receives the credential or an arbitrary HTTP client.
    pub fn request(&self, method: &str, path: &str, data: &Value) -> Result<Value> {
        route(path)?;
        if method == "GET" && path == "/health" {
            return self.status();
        }
        let agent = interactive_agent(false);
        let url = format!("{}{path}", self.state.base_url);
        let payload = if data.is_null() {
            "{}".to_owned()
        } else {
            data.to_string()
        };
        let mut reply = match method {
            "GET" => agent
                .get(&url)
                .header("Authorization", &self.bearer)
                .call()?,
            "POST" => agent
                .post(&url)
                .header("Authorization", &self.bearer)
                .header("Content-Type", "application/json")
                .send(payload)?,
            "PUT" => agent
                .put(&url)
                .header("Authorization", &self.bearer)
                .header("Content-Type", "application/json")
                .send(payload)?,
            _ => return Err("unsupported session method".into()),
        };
        self.verify(&reply)?;
        let bytes = reply
            .body_mut()
            .with_config()
            .limit(if path == "/export" {
                128 * 1024 * 1024
            } else {
                32 * 1024 * 1024
            })
            .read_to_vec()?;
        let value: Value = serde_json::from_slice(&bytes)?;
        if !reply.status().is_success() && value["ok"] != false {
            return Err("session request failed".into());
        }
        Ok(value)
    }
    pub fn ask(&self, body: &Value, mut event: impl FnMut(&Value) -> Result<()>) -> Result<()> {
        use std::io::{BufRead, BufReader, Read};
        let mut reply = interactive_agent(true)
            .post(format!("{}/ask", self.state.base_url))
            .header("Authorization", &self.bearer)
            .header("Content-Type", "application/json")
            .header("Accept", "text/event-stream")
            .send(body.to_string())?;
        self.verify(&reply)?;
        if !reply.status().is_success() {
            self.response(reply)?;
            return Err("could not start the request".into());
        }
        if !reply
            .headers()
            .get("content-type")
            .is_some_and(|s| s.as_bytes().starts_with(b"text/event-stream"))
        {
            return Err("expected a stream from Happy Bot".into());
        }
        let mut reader = BufReader::new(reply.body_mut().as_reader());
        let mut line = String::new();
        loop {
            line.clear();
            if (&mut reader).take(8 * 1024 * 1024).read_line(&mut line)? == 0 {
                return Err("the reply was interrupted".into());
            }
            if !line.ends_with('\n') {
                return Err("event was too large or incomplete".into());
            }
            if let Some(data) = line.strip_prefix("data:") {
                let value: Value = serde_json::from_str(data)?;
                event(&value)?;
                if matches!(value["type"].as_str(), Some("done" | "error")) {
                    return Ok(());
                }
            }
        }
    }
}
#[cfg(test)]
mod tests {
    use super::route;
    #[test]
    fn only_session_relative_routes() {
        for bad in [
            "",
            "https://elsewhere/",
            "//elsewhere",
            "/../secret",
            "/\\x",
            "/x#t",
            "/x?y=\r\n",
        ] {
            assert!(route(bad).is_err());
        }
        assert!(route("/conversation?id=chat_1").is_ok());
    }
}
