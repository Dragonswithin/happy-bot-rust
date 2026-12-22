//! Applies Python-compatible semantic checks after typed config decoding. Each group modifies
//! only its in-memory snapshot. A rejected path, range or cross-reference aborts the whole
//! load and gives the settings loader a diagnostic before anything reaches an HTTP client.
use super::{Checked, Choices, valid};
use crate::schema::*;
use std::{
    collections::BTreeSet,
    path::{Component, Path, PathBuf},
};
pub(super) fn path(value: &str, home: &Path, normalize: bool) -> String {
    let expanded = if value == "~" {
        home.to_owned()
    } else if let Some(v) = value
        .strip_prefix('~')
        .filter(|v| v.starts_with(std::path::is_separator))
    {
        home.join(v.trim_start_matches(std::path::is_separator))
    } else {
        #[cfg(target_os = "linux")]
        if let Some(named) = value.strip_prefix('~') {
            let (name, tail) = named.split_once('/').unwrap_or((named, ""));
            if let Ok(Some(user)) = nix::unistd::User::from_name(name)
                && user.dir.is_absolute()
            {
                let mut base = user.dir;
                if !tail.is_empty() {
                    base.push(tail.trim_start_matches('/'));
                }
                return normalized(&base, normalize);
            }
        }
        PathBuf::from(value)
    };
    normalized(&expanded, normalize)
}
fn normalized(expanded: &Path, normalize: bool) -> String {
    if !normalize || !expanded.is_absolute() {
        return expanded.display().to_string();
    }
    let mut p = PathBuf::new();
    for c in expanded.components() {
        match c {
            Component::ParentDir => {
                p.pop();
            }
            Component::CurDir => {}
            _ => p.push(c),
        }
    }
    p.display().to_string()
}
/// Absolute on this system, or below a home folder (`~`).
pub(super) fn rooted(value: &str) -> bool {
    value.starts_with('~') || Path::new(value).is_absolute()
}
fn trim(s: &mut String) {
    *s = s.trim().to_owned()
}
pub(super) fn unique(v: &mut Vec<String>) {
    let mut seen = BTreeSet::new();
    v.retain(|s| seen.insert(s.clone()));
}
pub(super) fn name_valid(s: &str, limit: usize, spaces: bool) -> bool {
    !s.is_empty()
        && s.len() <= limit
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"_.-".contains(&b) || spaces && b == b' ')
}
fn web(s: &str) -> bool {
    let Some((_, rest)) = s.split_once("://") else {
        return false;
    };
    let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
    !authority.is_empty()
        && !authority.ends_with(':')
        && !authority.contains(['@', '%', '\\'])
        && !s.chars().any(char::is_control)
        && url::Url::parse(s).is_ok_and(|u| {
            matches!(u.scheme(), "http" | "https") && u.host().is_some() && u.port() != Some(0)
        })
}
fn single_line(value: &str, limit: usize, key: &str) -> Checked<()> {
    valid(
        value.chars().count() <= limit && !value.contains(['\r', '\n']),
        format!("{key} must be one line of at most {limit} characters"),
    )
}

impl ToolServer {
    pub(super) fn normalize(&mut self, name: &str) -> Checked<()> {
        valid(
            name_valid(name, 64, false),
            format!("tool server '{name}': names use letters, digits, '_', '.' or '-' (max 64)"),
        )?;
        single_line(
            &self.description,
            200,
            &format!("tool server '{name}': 'description'"),
        )?;
        for s in [&mut self.command, &mut self.url, &mut self.description] {
            trim(s)
        }
        valid(
            self.command.is_empty() != self.url.is_empty(),
            format!(
                "tool server '{name}': 'command' is required (or give 'url' for an HTTP server, but not both)"
            ),
        )?;
        valid(
            self.url.is_empty()
                || self.url.starts_with("http://")
                || self.url.starts_with("https://"),
            format!("tool server '{name}': 'url' must start with http:// or https://"),
        )?;
        Ok(())
    }
}
impl Agent {
    pub(super) fn normalize(&mut self, c: &Choices) -> Checked<()> {
        for (k, v, lo, hi) in [
            ("max_steps", self.max_steps, 5, 200),
            ("notify_after_seconds", self.notify_after_seconds, 0, 3600),
            (
                "command_timeout_seconds",
                self.command_timeout_seconds,
                5,
                1800,
            ),
        ] {
            valid(
                (lo..=hi).contains(&v),
                format!("'agent': '{k}' must be a whole number from {lo} to {hi}"),
            )?;
        }
        valid(
            self.instructions.chars().count() <= 4000,
            "'agent': 'instructions' may be at most 4000 characters",
        )?;
        valid(
            self.terminal.is_empty() || c.terminals.contains(&self.terminal),
            format!(
                "'agent': 'terminal' must be empty (automatic) or one of {}",
                c.terminals.join(", ")
            ),
        )?;
        for g in &self.disabled_tool_groups {
            valid(
                c.tool_groups.contains(g),
                format!(
                    "'agent': unknown tool group '{g}' (known: {})",
                    c.tool_groups.join(", ")
                ),
            )?
        }
        self.disabled_tool_groups.sort();
        self.disabled_tool_groups.dedup();
        trim(&mut self.instructions);
        let suggested = Self::default().instructions;
        if self.remembered_facts.is_none()
            && let Some(tail) = self.instructions.strip_prefix(&format!("{suggested}\n"))
            && tail
                .lines()
                .all(|l| l.trim().is_empty() || l.starts_with("- "))
        {
            let mut candidates: Vec<_> = tail
                .lines()
                .filter_map(|l| l.strip_prefix("- "))
                .map(|s| FactInput::Legacy(s.into()))
                .collect();
            if Self::validate_facts(&mut candidates).is_ok() {
                self.remembered_facts = Some(candidates);
                self.instructions = suggested;
                return Ok(());
            }
        }
        Self::validate_facts(self.remembered_facts.get_or_insert_default())
    }
    fn validate_facts(facts: &mut [FactInput]) -> Checked<()> {
        let mut seen = BTreeSet::new();
        let mut prompts = BTreeSet::new();
        valid(
            facts.len() <= 100,
            "Remembered facts must be a list of at most 100 entries.",
        )?;
        for fact in facts {
            if let FactInput::Legacy(text) = fact {
                *fact = FactInput::Fact(Fact {
                    text: std::mem::take(text),
                    prompt: String::new(),
                    local_only: true,
                })
            }
            if let FactInput::Fact(f) = fact {
                f.text = f.text.split_whitespace().collect::<Vec<_>>().join(" ");
                valid(
                    !f.text.is_empty() && f.text.chars().count() <= 500,
                    "A remembered fact needs 1–500 characters.",
                )?;
                valid(
                    matches!(f.prompt.as_str(), "" | "name" | "language" | "units"),
                    "Unknown remembered fact prompt.",
                )?;
                valid(
                    f.prompt.is_empty() || prompts.insert(f.prompt.clone()),
                    "This prompt already has a saved answer.",
                )?;
                let prefix = match f.prompt.as_str() {
                    "name" => "Preferred name: ",
                    "language" => "Preferred language: ",
                    "units" => "Preferred measurement units: ",
                    _ => "",
                };
                valid(
                    seen.insert(caseless::default_case_fold_str(&format!(
                        "{prefix}{}",
                        f.text
                    ))),
                    "That fact is already remembered.",
                )?;
            }
        }
        Ok(())
    }
}
impl Model {
    pub(super) fn normalize(&mut self, name: &str, c: &Choices) -> Checked<()> {
        let w = format!("model '{name}'");
        valid(
            name_valid(name, 64, false),
            format!("{w}: names use letters, digits, '_', '.' or '-' (max 64)"),
        )?;
        valid(
            c.providers.contains(&self.provider),
            format!("{w}: 'provider' must be one of {}", c.providers.join(", ")),
        )?;
        valid(
            self.base_url.starts_with("http://") || self.base_url.starts_with("https://"),
            format!("{w}: 'base_url' must start with http:// or https://"),
        )?;
        self.base_url = self.base_url.trim_end_matches('/').into();
        valid(
            self.routing_hint.chars().count() <= 300,
            format!("{w}: routing_hint must be at most 300 characters"),
        )?;
        valid(
            self.thinking.len() <= 16 && self.thinking.bytes().all(|c| c.is_ascii_lowercase()),
            format!("{w}: thinking must be empty or a lowercase level name"),
        )?;
        for v in [&mut self.model, &mut self.api_key, &mut self.routing_hint] {
            trim(v)
        }
        valid(!self.model.is_empty(), format!("{w}: 'model' is required"))?;
        valid(
            self.context_window == 0 || (1024..=10_000_000).contains(&self.context_window),
            format!("{w}: invalid context window"),
        )?;
        for (k, price) in [
            ("input_price", Some(&self.input_price)),
            ("output_price", Some(&self.output_price)),
            ("cache_read_price", self.cache_read_price.as_ref()),
            ("cache_write_price", self.cache_write_price.as_ref()),
        ] {
            valid(
                price.is_none_or(|v| v.as_f64().is_some_and(|f| (0.0..=10000.).contains(&f))),
                format!("{w}: '{k}' must be a number from 0 (per million tokens)"),
            )?;
        }
        valid(
            (0..=1_000_000).contains(&self.max_reply_tokens),
            format!("{w}: max_reply_tokens must be a whole number from 0 to 1,000,000"),
        )?;
        valid(
            self.monthly_cap
                .as_f64()
                .is_some_and(|f| (0.0..=1e6).contains(&f)),
            format!("{w}: 'monthly_cap' must be a number, 0 for no limit"),
        )?;
        for (k, v) in std::mem::take(&mut self.headers) {
            valid(
                !k.trim().is_empty(),
                format!("{w}: 'headers' must map header names to text values"),
            )?;
            self.headers.insert(k.trim().into(), v);
        }
        let p = &mut self.routing_profile;
        if !p
            .identity
            .as_ref()
            .is_some_and(|ids| ids.iter().eq([&self.provider, &self.base_url, &self.model]))
        {
            *p = Profile::default();
            return Ok(());
        }
        p.tools.get_or_insert(ToolRating::Unknown);
        p.reply_ms.get_or_insert(0);
        p.first_text_ms.get_or_insert(0);
        p.answer_failed.get_or_insert(false);
        let picture = p.picture.get_or_insert_with(|| "skip".into());
        valid(
            matches!(picture.as_str(), "pass" | "skip" | "warn" | "fail"),
            format!("{w}: invalid compatibility result"),
        )?;
        for v in [
            p.reply_ms,
            p.first_text_ms,
            p.warm_first_text_ms,
            p.cold_first_text_ms,
        ]
        .into_iter()
        .flatten()
        {
            valid(
                (0..=86_400_000).contains(&v),
                format!("{w}: invalid reply time"),
            )?
        }
        Ok(())
    }
}
pub(super) fn features(s: &mut Config, c: &Choices, home: &Path) -> Checked<()> {
    for (k, v) in [
        ("large_downloads", Some(&mut s.storage.large_downloads)),
        ("archives", s.storage.archives.as_mut()),
        ("models", s.storage.models.as_mut()),
        ("pictures", s.storage.pictures.as_mut()),
    ] {
        if let Some(v) = v {
            valid(
                v.chars().count() <= 4096 && !v.contains('\0'),
                format!("storage.{k} must be a folder path"),
            )?;
            *v = path(v.trim(), home, true);
            valid(
                v.is_empty() || Path::new(v).is_absolute(),
                format!("storage.{k} must be an absolute path"),
            )?;
        }
    }
    for (k, v) in [
        ("notes_file", &mut s.personal.notes_file),
        ("todo_file", &mut s.personal.todo_file),
    ] {
        trim(v);
        valid(
            v.is_empty() || rooted(v),
            format!("'personal': '{k}' must be empty or an absolute path"),
        )?;
        *v = path(v, home, false)
    }
    for (name, mut r) in std::mem::take(&mut s.routines) {
        valid(
            name_valid(&name, 60, true) && !name.trim().is_empty(),
            "invalid routine name",
        )?;
        valid(
            !r.watch_folder.chars().any(char::is_control),
            format!("routine '{name}': invalid watch_folder"),
        )?;
        if r.watch_folder.trim().is_empty() {
            r.watch_folder.clear();
        }
        valid(
            !r.drive_label.contains('/'),
            format!("routine '{name}': invalid drive_label"),
        )?;
        for (key, v, limit) in [
            ("drive_label", &r.drive_label, 64),
            ("on_network", &r.on_network, 100),
            ("on_device", &r.on_device, 100),
            ("on_display", &r.on_display, 100),
        ] {
            single_line(v, limit, &format!("routine '{name}': '{key}'"))?;
        }
        valid(
            r.request.chars().count() <= 2000,
            format!("routine '{name}': 'request' is too long"),
        )?;
        for v in [
            &mut r.request,
            &mut r.schedule,
            &mut r.drive_label,
            &mut r.on_network,
            &mut r.on_device,
            &mut r.on_display,
        ] {
            trim(v)
        }
        valid(
            r.schedule.is_empty()
                || !r.schedule.contains(['\r', '\n'])
                    && r.schedule.parse::<oncalendar::CalendarEvent>().is_ok(),
            format!("routine '{name}': invalid calendar schedule"),
        )?;
        valid(
            !r.request.is_empty(),
            format!("routine '{name}': 'request' must be text of 1 to 2000 characters"),
        )?;
        r.watch_folder = path(&r.watch_folder, home, false);
        valid(
            r.watch_folder.is_empty() || Path::new(&r.watch_folder).is_absolute(),
            format!("routine '{name}': 'watch_folder' must be empty or an absolute path"),
        )?;
        valid(
            (0..=99).contains(&r.battery_below),
            "invalid routine battery threshold",
        )?;
        s.routines.insert(name.trim().into(), r);
    }
    for (name, windows) in &s.layouts {
        valid(name_valid(name, 60, true), "invalid layout name")?;
        valid(
            (1..=50).contains(&windows.len()),
            format!("layout '{name}' must list 1 to 50 windows"),
        )?;
        for w in windows {
            valid(
                !w.app.is_empty(),
                format!("layout '{name}': every window needs its application ('app')"),
            )?;
            for (k, v) in [
                ("x", w.x),
                ("y", w.y),
                ("width", w.width),
                ("height", w.height),
            ] {
                valid(
                    (-100000..=100000).contains(&v),
                    format!("layout '{name}': '{k}' must be a whole number of pixels"),
                )?;
            }
        }
    }
    single_line(&s.home.url, 2000, "home.url")?;
    single_line(&s.home.token, 2000, "home.token")?;
    trim(&mut s.home.url);
    for (group, v) in [
        ("photos", &mut s.photos.url),
        ("home", &mut s.home.url),
        ("pictures", &mut s.pictures.url),
    ] {
        valid(
            v.is_empty() || web(v.trim_end_matches('/')),
            format!("{group}.url must be an http:// or https:// address"),
        )?;
        *v = v.trim_end_matches('/').into();
    }
    valid(
        s.photos.library_folder.is_empty() || Path::new(&s.photos.library_folder).is_absolute(),
        "photos.library_folder must be an absolute folder",
    )?;
    for (key, price) in [
        ("price", s.pictures.price),
        ("monthly_cap", s.pictures.monthly_cap),
    ] {
        valid(
            price >= 0.0,
            format!("pictures.{key} must be a number of at least 0"),
        )?;
    }
    for (key, value) in [
        ("photos.api_key", &s.photos.api_key),
        ("pictures.api_key", &s.pictures.api_key),
        ("pictures.model", &s.pictures.model),
    ] {
        valid(
            value.chars().count() <= 512,
            format!("{key} may contain at most 512 characters"),
        )?;
    }
    for v in [
        &mut s.photos.api_key,
        &mut s.home.token,
        &mut s.pictures.api_key,
        &mut s.pictures.model,
    ] {
        trim(v)
    }
    let p = &mut s.photos;
    valid(
        p.folders.len() <= 20 && p.folders.iter().all(|f| Path::new(f).is_absolute()),
        "photos.folders must be a list of at most 20 absolute folders",
    )?;
    for f in &mut p.folders {
        *f = path(f, home, true)
    }
    unique(&mut p.folders);
    valid(
        matches!(p.source.as_str(), "folders" | "immich"),
        "photos.source must be \"immich\" or \"folders\"",
    )?;
    if p.enabled && p.source == "immich" {
        valid(
            !p.url.is_empty() && !p.api_key.is_empty(),
            "photos: an address and an API key are needed to turn photo search on",
        )?;
    }
    if p.enabled && p.source == "folders" {
        valid(
            !p.folders.is_empty(),
            "photos: choose at least one folder of photos",
        )?;
    }
    valid(
        c.picture_services.contains(&s.pictures.service)
            && matches!(s.pictures.quality.as_str(), "standard" | "higher"),
        "invalid picture service or quality",
    )?;
    valid(
        !s.pictures.enabled || !s.pictures.url.is_empty(),
        "pictures: an address is needed to turn picture making on",
    )?;
    valid(
        s.office.suite.is_empty() || c.office_suites.contains(&s.office.suite),
        "'office': unknown suite",
    )?;
    let v = &mut s.voice;
    for t in [
        &mut v.api_key,
        &mut v.language,
        &mut v.model,
        &mut v.base_url,
        &mut v.dispatcher_voice,
        &mut v.whisper_model,
        &mut v.piper_model,
    ] {
        trim(t)
    }
    v.base_url = v.base_url.trim_end_matches('/').into();
    valid(
        v.base_url.is_empty()
            || v.base_url.starts_with("http://")
            || v.base_url.starts_with("https://"),
        "'voice': 'base_url' must start with http:// or https://",
    )?;
    valid(
        matches!(v.speech_engine.as_str(), "dispatcher" | "piper"),
        "Choose Speech Dispatcher or Piper.",
    )?;
    valid(
        (0..=9999).contains(&v.piper_speaker),
        "'voice': 'piper_speaker' must be a speaker number from 0",
    )?;
    valid(
        v.language.is_empty()
            || (2..=3).contains(&v.language.len())
                && v.language.bytes().all(|b| b.is_ascii_lowercase()),
        "'voice': 'language' must be a two- or three-letter code such as en",
    )?;
    let d = &mut s.pim.dav;
    let m = &mut s.pim.mail;
    for (key, v, limit) in [
        ("dav.url", &mut d.url, 300),
        ("dav.user", &mut d.user, 300),
        ("dav.password", &mut d.password, 500),
        ("dav.default_calendar", &mut d.default_calendar, 300),
        ("dav.certificate", &mut d.certificate, 1000),
        ("mail.address", &mut m.address, 300),
        ("mail.imap_host", &mut m.imap_host, 300),
        ("mail.smtp_host", &mut m.smtp_host, 300),
        ("mail.user", &mut m.user, 300),
        ("mail.password", &mut m.password, 500),
        ("mail.drafts_folder", &mut m.drafts_folder, 300),
    ] {
        single_line(v, limit, &format!("pim.{key}"))?;
        trim(v)
    }
    valid(
        d.url.is_empty() || web(&d.url),
        "pim.dav.url must be a web address",
    )?;
    valid(
        d.certificate.is_empty() || Path::new(&d.certificate).is_absolute(),
        "pim.dav.certificate must be an absolute file path",
    )?;
    valid(
        m.address.is_empty() || m.address.contains('@'),
        "pim.mail.address must be an email address",
    )?;
    for (k, list) in [
        ("calendars", &mut d.calendars),
        ("address_books", &mut d.address_books),
    ] {
        valid(
            list.len() <= 50 && list.iter().all(|v| web(v)),
            format!("pim.dav.{k} must be a list of web addresses"),
        )?;
        unique(list);
    }
    valid(
        d.default_calendar.is_empty() || d.calendars.contains(&d.default_calendar),
        "pim.dav.default_calendar must be one of the chosen calendars",
    )?;
    for (name, port, security) in [
        ("imap", m.imap_port, &m.imap_security),
        ("smtp", m.smtp_port, &m.smtp_security),
    ] {
        valid(
            (1..=65535).contains(&port),
            format!("pim.mail.{name}_port must be a port number"),
        )?;
        valid(
            matches!(security.as_str(), "ssl" | "starttls"),
            format!("pim.mail.{name}_security must be ssl or starttls"),
        )?;
    }
    let idx = &mut s.semantic_search;
    valid(
        idx.folders.len() <= 32,
        "Choose at most 32 document folders.",
    )?;
    unique(&mut idx.folders);
    valid(
        (10_000..=50_000_000).contains(&idx.max_chars),
        "Choose how much text to read from each document.",
    )?;
    valid(
        (0..=100000).contains(&idx.max_file_mb),
        "Choose a largest file size from 0 (no limit) to 100000 MB.",
    )?;
    valid(
        idx.folders
            .iter()
            .all(|p| Path::new(p).is_absolute() && !p.contains('\0'))
            && (idx.model.is_empty() && idx.folders.is_empty()
                || c.index_models.contains(&idx.model) && !idx.folders.is_empty()),
        "Choose document folders and a supported file search model.",
    )
}
