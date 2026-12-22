//! Update running services from a committed profile. Never wait for a service
//! manager while holding the profile writer, archive or health status lock.
use super::{Arc, Config, Fault, Mutex, Result, Session, Settings, Update, Value, json};
use crate::session::{history, library, photos, routines, speech};
use happy_bot_core::SessionState;
use std::time::Duration;
use tokio::sync::{Semaphore, oneshot};

#[derive(Default)]
struct Changes {
    retention: bool,
    routines: bool,
    library: bool,
    voice: bool,
    photos: bool,
}
impl Changes {
    fn between(before: &Config, after: &Config) -> Self {
        Self {
            retention: before.history_days != after.history_days,
            routines: json!(before.routines) != json!(after.routines),
            library: json!(before.library) != json!(after.library),
            voice: json!(before.voice) != json!(after.voice),
            photos: before.photos != after.photos
                || before.agent.local_only != after.agent.local_only,
        }
    }
}

struct Applied {
    settings: Arc<Settings>,
    retry: Changes,
}

#[derive(Default)]
struct Status {
    error: String,
    pending: bool,
    context: String,
    activity: String,
}

pub(super) struct Runtime {
    applied: Mutex<Applied>,
    status: Mutex<Status>,
}

impl Runtime {
    pub(super) fn new(settings: Arc<Settings>) -> Self {
        let retry = Changes {
            routines: true,
            ..Default::default()
        };
        Self {
            applied: Mutex::new(Applied { settings, retry }),
            status: Default::default(),
        }
    }
}

impl Session {
    pub(in crate::session) fn context_activity(&self, kind: &str) {
        let mut status = self
            .profile()
            .runtime
            .status
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        status.context = kind.chars().take(64).collect();
        status.activity = chrono::Local::now().to_rfc3339();
    }

    pub(in crate::session) fn runtime_status(&self, state: &mut SessionState) {
        let status = self
            .profile()
            .runtime
            .status
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        state.last_error.clone_from(&status.error);
        state.last_context_kind.clone_from(&status.context);
        state.last_activity_at.clone_from(&status.activity);
    }

    pub(in crate::session) fn applying_settings(&self) -> bool {
        self.profile()
            .runtime
            .status
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .pending
    }

    pub(in crate::session) fn reconcile(&self) -> String {
        self.apply_changes(false)
    }

    /// The latest snapshot is read *inside* the effects lock. If two writes
    /// finish out of order an older task can only reconcile the newer value.
    fn apply_changes(&self, imported: bool) -> String {
        let runtime = &self.profile().runtime;
        let mut applied = runtime.applied.lock().unwrap_or_else(|e| e.into_inner());
        runtime
            .status
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .pending = true;
        let settings = self.settings();
        let c = &settings.value;
        let changes = Changes::between(&applied.settings.value, c);
        let mut retry = Changes::default();
        let mut problems = Vec::new();
        if (imported || changes.retention || applied.retry.retention)
            && let Err(e) = self.archive.retention(c.history_days)
        {
            retry.retention = true;
            problems.push(format!("Could not apply history retention. {}", e.message));
        }
        self.monitor.nudges.notify_one();
        if changes.photos {
            photos::follow(self, applied.settings.value.photos != c.photos);
        }
        if changes.voice {
            speech::settings_saved();
        }
        if changes.routines || applied.retry.routines {
            let issues = routines::sync(c);
            retry.routines = !issues.is_empty();
            problems.extend(issues);
        }
        if (changes.library || applied.retry.library)
            && let Err(error) = library::saved(c)
        {
            retry.library = true;
            problems.push(error);
        }
        *applied = Applied { settings, retry };
        let mut status = runtime.status.lock().unwrap_or_else(|e| e.into_inner());
        status.pending = false;
        status.error = problems.join(" ");
        status.error.clone()
    }

    /// A write can no longer be cancelled after commit. Send that result
    /// independently of finishing service changes, even if the client leaves.
    pub(in crate::session) async fn save_and_apply(self: Arc<Self>, update: Update) -> Result {
        static SAVES: Semaphore = Semaphore::const_new(8);
        let permit = SAVES.try_acquire().map_err(|_| {
            Fault::new(
                "busy",
                "Previous settings changes are still being applied. Please try again.",
            )
        })?;
        let (send, committed) = oneshot::channel();
        let worker = tokio::task::spawn_blocking(move || {
            let _permit = permit;
            let imported = matches!(update, Update::Import(_));
            let result = match update {
                Update::Import(body) => history::import(&self, &body["data"]),
                Update::Settings(input) => super::route(&self, &input),
            };
            let ok = result.is_ok();
            let _ = send.send(result);
            if ok {
                self.apply_changes(imported)
            } else {
                String::new()
            }
        });
        let mut reply = committed
            .await
            .map_err(|_| Fault::failed("Could not confirm the settings save."))??;
        let warning = match tokio::time::timeout(Duration::from_secs(2), worker).await {
            Ok(Ok(message)) => message,
            Ok(Err(_)) => "Settings saved. Could not finish updating background services.".into(),
            Err(_) => {
                reply["pending"] = Value::Bool(true);
                "Settings saved. Background services are still updating. Check Setup for progress."
                    .into()
            }
        };
        if !warning.is_empty() {
            reply["warning"] = warning.into();
        }
        Ok(reply)
    }
}
