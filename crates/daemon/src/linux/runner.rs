//! Plasma's DBus runner. Opaque, one-use handles refer to the sender's
//! latest query. KRunner never receives private chat titles or executable argv.
use super::{Session, actions, assistant, bus, search, store, system, web};
use happy_bot_core::search::{Action, Hit, query};
use serde_json::json;
use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use zbus::{
    message::Header,
    zvariant::{OwnedValue, Str},
};

const SERVICE: &str = "io.github.dragonswithin.HappyBot.Runner";
type Row = (
    String,
    String,
    String,
    i32,
    f64,
    HashMap<String, OwnedValue>,
);

enum Choice {
    Quick(Action),
    File(Hit),
    Ask(String),
}

tokio::task_local! { pub(super) static ACTIVATION: String; }
struct Results {
    token: String,
    nonce: String,
    started: Instant,
    revision: f64,
    items: HashMap<String, Choice>,
}
impl Results {
    fn valid(&self) -> bool {
        self.started.elapsed() < Duration::from_secs(120) && self.revision == web::revision()
    }
    fn push(
        &mut self,
        label: &str,
        icon: &str,
        subtitle: &str,
        score: (i32, f64),
        item: Choice,
    ) -> Row {
        let id = format!("{}-{}", self.nonce, self.items.len());
        self.items.insert(id.clone(), item);
        (
            id,
            label.to_owned(),
            icon.to_owned(),
            score.0,
            score.1,
            HashMap::from([("subtext".into(), Str::from(subtitle.to_owned()).into())]),
        )
    }
}
struct Runner {
    s: Arc<Session>,
    pending: Mutex<HashMap<String, Results>>,
}
async fn peer(header: Header<'_>) -> Option<String> {
    let sender = header.sender()?.as_str().to_owned();
    let bus = bus::proxy(
        "org.freedesktop.DBus",
        "/org/freedesktop/DBus",
        "org.freedesktop.DBus",
    )
    .await
    .ok()?;
    for app in ["org.kde.krunner", "org.kde.plasmashell"] {
        let owner: zbus::Result<String> = bus.call("GetNameOwner", &(app,)).await;
        if owner.as_deref().ok() == Some(&sender) {
            return Some(sender);
        }
    }
    None
}

#[zbus::interface(name = "org.kde.krunner1")]
impl Runner {
    fn config(&self) -> HashMap<String, OwnedValue> {
        HashMap::from([("MinLetterCount".into(), 3i32.into())])
    }
    fn set_activation_token(&self, token: &str, #[zbus(header)] header: Header<'_>) {
        if token.len() <= 4096
            && !token.chars().any(char::is_control)
            && let Some(sender) = header.sender()
            && let Ok(mut wait) = self.pending.lock()
            && let Some(batch) = wait.get_mut(sender.as_str())
        {
            batch.token = token.to_owned();
        }
    }
    // Plasma sends Teardown before Run. Discard the previous activation token,
    // retaining the one-shot choice long enough for the following Run.
    fn teardown(&self, #[zbus(header)] header: Header<'_>) {
        self.set_activation_token("", header);
    }
    fn actions(&self) -> Vec<(String, String, String)> {
        vec![]
    }
    #[zbus(name = "Match")]
    async fn matches(&self, input: &str, #[zbus(header)] header: Header<'_>) -> Vec<Row> {
        let Some(sender) = peer(header).await else {
            return vec![];
        };
        let Ok(nonce) = store::random_id() else {
            return vec![];
        };
        let mut batch = Results {
            nonce,
            started: Instant::now(),
            revision: web::revision(),
            token: String::new(),
            items: HashMap::new(),
        };
        let text = query(input);
        {
            let Ok(mut wait) = self.pending.lock() else {
                return vec![];
            };
            wait.retain(|_, r| r.started.elapsed() < Duration::from_secs(120));
            wait.remove(&sender);
            if text.chars().count() < 3
                || search::private(&text, &self.s.settings().value, &self.s.token, false)
            {
                return vec![];
            }
            wait.insert(
                sender.clone(),
                Results {
                    nonce: batch.nonce.clone(),
                    started: batch.started,
                    revision: batch.revision,
                    token: String::new(),
                    items: HashMap::new(),
                },
            );
        }
        let (quick, files) = tokio::join!(
            actions::quick_results(self.s.clone(), text.clone(), "all".into()),
            tokio::time::timeout(
                Duration::from_millis(1200),
                search::files(self.s.clone(), text.clone(), 5)
            )
        );
        let mut rows = vec![];
        for hit in quick.unwrap_or_default() {
            if let Ok(action) = serde_json::from_value::<Action>(hit["action"].clone()) {
                let i = rows.len();
                rows.push(batch.push(
                    hit["title"].as_str().unwrap_or_default(),
                    hit["icon"].as_str().unwrap_or_default(),
                    hit["subtitle"].as_str().unwrap_or_default(),
                    (
                        if i == 0 { 100 } else { 30 },
                        (0.9 - i as f64 * 0.05).max(0.1),
                    ),
                    Choice::Quick(action),
                ));
            }
        }
        for (i, hit) in files
            .ok()
            .and_then(Result::ok)
            .unwrap_or_default()
            .into_iter()
            .enumerate()
        {
            rows.push(batch.push(
                &hit.title.clone(),
                "document-open",
                &hit.location.clone(),
                (30, 0.6 - i as f64 * 0.05),
                Choice::File(hit),
            ));
        }
        rows.push(batch.push(
            &format!("Ask the assistant: {text}"),
            "tools-wizard",
            "The answer arrives as a notification",
            (70, 0.3),
            Choice::Ask(text),
        ));
        if let Ok(mut wait) = self.pending.lock()
            && let Some(r) = wait.get_mut(&sender)
            && r.nonce == batch.nonce
            && batch.valid()
        {
            *r = batch;
            return rows;
        }
        vec![]
    }
    async fn run(&self, match_id: &str, action_id: &str, #[zbus(header)] header: Header<'_>) {
        if !action_id.is_empty() {
            return;
        }
        let Some(sender) = peer(header).await else {
            return;
        };
        let selected = self.pending.lock().ok().and_then(|mut wait| {
            let r = wait.get_mut(&sender)?;
            if !r.valid() {
                return None;
            }
            let selected = r.items.remove(match_id)?;
            let token = wait.remove(&sender)?.token;
            Some((selected, token))
        });
        let Some((selected, token)) = selected else {
            return;
        };
        let s = self.s.clone();
        tokio::spawn(ACTIVATION.scope(token, async move {
            let message = match selected {
                Choice::Quick(action) => actions::quick_action(&s, action)
                    .await
                    .err()
                    .map(|e| e.message),
                Choice::File(hit) => actions::open_hit(&s, hit)
                    .await
                    .err()
                    .map(|e| e.error.to_owned()),
                Choice::Ask(text) => Some(
                    assistant::background(s, json!({"message":text,"notify":true}))
                        .await
                        .unwrap_or_else(|e| e.message),
                ),
            };
            if let Some(msg) = message {
                system::notify(
                    "Happy Bot",
                    &msg.chars().take(800).collect::<String>(),
                    "normal",
                )
                .await;
            }
        }));
    }
}
pub(super) async fn start(s: Arc<Session>) {
    if let Ok(bus) = bus::session().await
        && let Ok(true) = bus
            .object_server()
            .at(
                "/runner",
                Runner {
                    s,
                    pending: Mutex::default(),
                },
            )
            .await
        && bus.request_name(SERVICE).await.is_err()
    {
        eprintln!("KRunner registration unavailable.");
    }
}
