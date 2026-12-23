//! KDE-compatible Markdown checklists and timestamped notes. Unrelated lines,
//! bullet style and spacing are retained when a task changes.
use super::{
    Session,
    api::{Fault, Input, Result},
    documents,
    platform::{self, DesktopPlatform},
    reminders, store,
};
use chrono::{DateTime, Days, Local, Months, NaiveDate, NaiveTime, Utc};
use happy_bot_core::schema::Config;
use regex::Regex;
use serde::Serialize;
use serde_json::{Value, json};
use std::{collections::HashSet, path::PathBuf, sync::LazyLock};

pub(super) const NAMES: &[&str] = &[
    "add_note",
    "find_notes",
    "add_todo",
    "list_todos",
    "edit_todo",
    "complete_todo",
    "reopen_todo",
    "delete_todo",
];

fn path(c: &Config, notes: bool) -> Result<PathBuf> {
    let (configured, default) = if notes {
        (&c.personal.notes_file, "Notes.md")
    } else {
        (&c.personal.todo_file, "To-do.md")
    };
    let raw = if configured.is_empty() {
        let folders = platform::Native.folders(&c.folders);
        PathBuf::from(
            folders
                .get("Documents")
                .ok_or_else(|| Fault::invalid("Choose a Documents folder."))?,
        )
        .join(default)
    } else if let Some(path) = configured.strip_prefix("~/") {
        platform::home().join(path)
    } else {
        configured.into()
    };
    documents::destination(&raw)
}
fn plain(v: &Value) -> Result<String> {
    if v.is_null() {
        return Ok(String::new());
    }
    let s = v
        .as_str()
        .filter(|v| !v.contains('\0'))
        .ok_or_else(|| Fault::invalid("Enter plain text."))?;
    Ok(s.split_whitespace().collect::<Vec<_>>().join(" "))
}
fn date(s: &str) -> Result<NaiveDate> {
    NaiveDate::parse_from_str(s, "%Y-%m-%d")
        .ok()
        .filter(|d| d.to_string() == s && s.len() == 10 && !s.starts_with("0000"))
        .ok_or_else(|| Fault::invalid("The due date must be YYYY-MM-DD."))
}
fn next_date(start: NaiveDate, repeat: &str, today: NaiveDate) -> Result<NaiveDate> {
    let bad = || Fault::invalid("The next due date would be out of range.");
    let next = if repeat == "monthly" {
        let mut n = start.checked_add_months(Months::new(1)).ok_or_else(bad)?;
        while n < today {
            n = n.checked_add_months(Months::new(1)).ok_or_else(bad)?
        }
        n
    } else {
        let step = if repeat == "weekly" { 7 } else { 1 };
        let elapsed = (today - start).num_days().max(1) as u64;
        start
            .checked_add_days(Days::new(elapsed.div_ceil(step) * step))
            .ok_or_else(bad)?
    };
    date(&next.to_string())
}

static BULLET: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^(\s*[-*+] \[)([ xX])(\]\s+)(.*)$").unwrap());
static DUE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r" \(due ([0-9]{4}-[0-9]{2}-[0-9]{2})\)$").unwrap());
#[derive(Clone, Serialize)]
pub(super) struct Task {
    pub id: String,
    pub text: String,
    pub done: bool,
    pub due: String,
    group: String,
    priority: String,
    repeat: String,
    parent: String,
    pub reminder: String,
    successor: String,
    #[serde(skip)]
    index: usize,
    #[serde(skip)]
    migrated: bool,
    #[serde(skip)]
    defaulted: bool,
    #[serde(skip)]
    metadata: Value,
}
impl Task {
    fn new(id: String, index: usize) -> Self {
        Self {
            id,
            index,
            text: String::new(),
            done: false,
            due: String::new(),
            group: String::new(),
            priority: "none".into(),
            repeat: "none".into(),
            parent: String::new(),
            reminder: String::new(),
            successor: String::new(),
            migrated: false,
            defaulted: false,
            metadata: json!({}),
        }
    }
    fn parse(line: &str, index: usize, ids: &mut HashSet<String>) -> Option<Self> {
        let m = BULLET.captures(line)?;
        let mut title = &m[4];
        let mut meta = json!({});
        if let Some((text, raw)) = title
            .strip_suffix(" -->")
            .and_then(|v| v.rsplit_once(" <!-- happy-bot-task "))
            && let Ok(value @ Value::Object(_)) = serde_json::from_str(raw)
        {
            meta = value;
            title = text.trim_end();
        }
        let id = meta["id"].as_str().filter(|v| {
            v.len() == 32
                && v.bytes()
                    .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase())
                && !ids.contains(*v)
        });
        // A lookup from a read-only turn must not rewrite a user's file.
        // Keep untagged items stable until the first edit persists the IDs.
        let migrated = id.is_none();
        let mut id = id
            .map(str::to_owned)
            .unwrap_or_else(|| store::hash(format!("{index}\n{line}").as_bytes())[..32].to_owned());
        while !ids.insert(id.clone()) {
            id = store::hash(id.as_bytes())[..32].to_owned()
        }
        let mut task = Self::new(id, index);
        task.migrated = migrated;
        if let Some(due) = DUE.captures(title)
            && date(&due[1]).is_ok()
        {
            task.due = due[1].into();
            title = &title[..due.get(0)?.start()];
        }
        task.text = title.into();
        task.done = &m[2] != " ";
        for (key, field) in task.fields() {
            if let Some(s) = meta[key].as_str()
                && !matches!(key, "text" | "due")
            {
                *field = s.into()
            }
        }
        task.successor = meta["successor"].as_str().unwrap_or_default().into();
        task.metadata = meta;
        Some(task)
    }
    fn fields(&mut self) -> [(&'static str, &mut String); 7] {
        [
            ("text", &mut self.text),
            ("due", &mut self.due),
            ("group", &mut self.group),
            ("priority", &mut self.priority),
            ("repeat", &mut self.repeat),
            ("parent", &mut self.parent),
            ("reminder", &mut self.reminder),
        ]
    }
    fn line(&self, before: &str) -> String {
        let m = BULLET.captures(before);
        let (prefix, gap) = m.as_ref().map_or(("- [", "] "), |m| (&m[1], &m[3]));
        let check = if self.done { "x" } else { " " };
        let due = if self.due.is_empty() {
            String::new()
        } else {
            format!(" (due {})", self.due)
        };
        let mut meta = self.metadata.clone();
        let task = json!(self);
        for key in [
            "id",
            "group",
            "priority",
            "repeat",
            "parent",
            "reminder",
            "successor",
        ] {
            meta[key] = task[key].clone()
        }
        let encoded = meta.to_string().replace('-', r"\u002d");
        format!(
            "{prefix}{check}{gap}{}{due} <!-- happy-bot-task {encoded} -->",
            self.text
        )
    }
    fn edit(&mut self, fields: &Value, tasks: &[Task]) -> Result<()> {
        for (key, slot) in self.fields() {
            if let Some(v) = fields.get(key) {
                *slot = plain(v)?
            }
        }
        if !(1..=2000).contains(&self.text.chars().count()) || self.group.chars().count() > 120 {
            return Err(Fault::invalid(
                "Enter a task name up to 2,000 characters and a group up to 120 characters.",
            ));
        }
        if !self.due.is_empty() {
            date(&self.due)?;
        }
        if !matches!(self.priority.as_str(), "none" | "low" | "normal" | "high")
            || !matches!(
                self.repeat.as_str(),
                "none" | "daily" | "weekly" | "monthly"
            )
        {
            return Err(Fault::invalid(
                "Choose a supported priority and recurrence.",
            ));
        }
        if !self.parent.is_empty() {
            if self.id == self.parent
                || tasks.iter().any(|t| t.parent == self.id)
                || !tasks
                    .iter()
                    .any(|t| t.id == self.parent && t.parent.is_empty())
            {
                return Err(Fault::invalid("Select a top-level task as the parent."));
            }
            if self.repeat != "none" {
                return Err(Fault::invalid("A subtask cannot repeat."));
            }
        }
        if self.repeat != "none" && self.due.is_empty() {
            self.due = Local::now().date_naive().to_string();
            self.defaulted = true;
        }
        Ok(())
    }
    pub(super) fn reminder_time(&self) -> Result<Option<DateTime<Utc>>> {
        if self.reminder.is_empty() {
            return Ok(None);
        }
        let title = self.text.chars().take(80).collect::<String>();
        let invalid = || {
            Fault::invalid(format!(
                "The reminder for “{title}” needs a due date and a local time in HH:MM format."
            ))
        };
        let day = date(&self.due).map_err(|_| invalid())?;
        let time = NaiveTime::parse_from_str(&self.reminder, "%H:%M")
            .ok()
            .filter(|_| self.reminder.len() == 5)
            .ok_or_else(invalid)?;
        // A repeated wall-clock time fires once, on its first occurrence,
        // consistent with standalone reminders.
        let instant = reminders::first_instant(day.and_time(time)).ok_or_else(|| {
            Fault::invalid(format!(
                "The local time {} {} does not exist. Choose another reminder time for “{title}”.",
                self.due, self.reminder
            ))
        })?;
        Ok(Some(instant.with_timezone(&Utc)))
    }
    fn successor(&mut self, tasks: &[Task], lines: &mut Vec<String>) -> Result<()> {
        let start = date(&self.due)?;
        let due = next_date(start, &self.repeat, Local::now().date_naive())?;
        self.successor = store::random_id()?;
        let mut next = self.clone();
        next.id = self.successor.clone();
        next.successor.clear();
        next.done = false;
        next.due = due.to_string();
        next.reminder_time()?;
        lines.push(next.line(""));
        for old in tasks.iter().filter(|t| t.parent == self.id) {
            let mut child = old.clone();
            child.parent = next.id.clone();
            child.id = store::random_id()?;
            child.done = false;
            if !child.due.is_empty() {
                let day = due
                    .checked_add_signed(date(&child.due)? - start)
                    .ok_or_else(|| Fault::invalid("The new subtask date is out of range."))?;
                child.due = date(&day.to_string())?.to_string();
            }
            child.reminder_time()?;
            lines.push(child.line(""))
        }
        Ok(())
    }
}
fn parse(lines: &[String]) -> Vec<Task> {
    let mut ids = HashSet::new();
    lines
        .iter()
        .enumerate()
        .filter_map(|(i, line)| Task::parse(line, i, &mut ids))
        .collect()
}
fn select<'a>(tasks: &'a [Task], action: &str, a: &Value) -> Result<&'a Task> {
    if action == "complete" && a["id"].as_str().is_none_or(str::is_empty) {
        let wanted = a["item"].as_str().unwrap_or("").trim().to_lowercase();
        let mut found = tasks
            .iter()
            .filter(|t| !t.done)
            .enumerate()
            .filter_map(|(i, t)| {
                let matches = if wanted.bytes().all(|b| b.is_ascii_digit()) {
                    wanted == (i + 1).to_string()
                } else {
                    t.text.to_lowercase().contains(&wanted)
                };
                matches.then_some(t)
            });
        return found
            .next()
            .filter(|_| found.next().is_none())
            .ok_or_else(|| Fault::invalid("Choose one matching to-do by its id."));
    }
    tasks
        .iter()
        .find(|t| t.id == a["id"])
        .ok_or_else(|| Fault::invalid("That task no longer exists."))
}
fn update(lines: &mut Vec<String>, tasks: &[Task], action: &str, a: &Value) -> Result<Task> {
    let mut task = if action == "create" {
        Task::new(store::random_id()?, lines.len())
    } else {
        select(tasks, action, a)?.clone()
    };
    for t in tasks.iter().filter(|t| t.migrated) {
        lines[t.index] = t.line(&lines[t.index])
    }
    match action {
        "create" | "edit" => task.edit(a, tasks)?,
        "complete" | "reopen" => {
            let before = task.done;
            task.done = action == "complete";
            if task.done
                && !before
                && matches!(task.repeat.as_str(), "daily" | "weekly" | "monthly")
                && !task.due.is_empty()
                && !tasks.iter().any(|t| t.id == task.successor)
            {
                task.successor(tasks, lines)?;
            }
        }
        "delete" => {
            let mut removed = HashSet::from([task.id.as_str()]);
            loop {
                let count = removed.len();
                for t in tasks {
                    if removed.contains(t.parent.as_str()) {
                        removed.insert(t.id.as_str());
                    }
                }
                if removed.len() == count {
                    break;
                }
            }
            let drop = tasks
                .iter()
                .filter(|t| removed.contains(t.id.as_str()))
                .map(|t| t.index)
                .collect::<HashSet<_>>();
            let mut i = 0;
            lines.retain(|_| {
                i += 1;
                !drop.contains(&(i - 1))
            });
            return Ok(task);
        }
        _ => return Err(Fault::invalid("Unknown task action.")),
    }
    if action != "complete" {
        task.reminder_time()?;
    }
    if action == "create" {
        lines.push(task.line(""))
    } else {
        lines[task.index] = task.line(&lines[task.index])
    }
    Ok(task)
}

struct Sheet {
    file: PathBuf,
    original: Option<Vec<u8>>,
    lines: Vec<String>,
    eol: &'static str,
}
impl Sheet {
    fn open(c: &Config, notes: bool) -> Result<Self> {
        let file = path(c, notes)?;
        let original = documents::read(&file)?;
        let text = std::str::from_utf8(original.as_deref().unwrap_or_default())
            .map_err(|_| Fault::invalid("The Markdown file needs to use UTF-8."))?;
        let eol = if text.contains("\r\n") { "\r\n" } else { "\n" };
        let lines = text.lines().map(str::to_owned).collect();
        Ok(Self {
            file,
            original,
            lines,
            eol,
        })
    }
    fn commit(&self, tool: &str, label: &str) -> Result<()> {
        let mut body = self.lines.join(self.eol);
        if !body.is_empty() {
            body.push_str(self.eol)
        }
        documents::commit(
            &self.file,
            self.original.as_deref(),
            body.as_bytes(),
            Some((tool, label)),
        )
    }
    fn change(&mut self, items: &[Task], action: &str, fields: &Value) -> Result<Task> {
        let task = update(&mut self.lines, items, action, fields)?;
        let tool = if action == "create" {
            "add_todo".into()
        } else {
            format!("{action}_todo")
        };
        self.commit(&tool, &format!("{action} task: {}", task.text))?;
        Ok(task)
    }
}
fn sync(items: &[Task]) -> String {
    reminders::sync_tasks(items)
        .unwrap_or_else(|e| format!("Task reminder scheduling: {}", e.message))
}
pub(super) fn route(s: &Session, r: &Input) -> Result {
    let _lock = documents::EDIT.lock().map_err(|_| store::storage())?;
    let mut sheet = Sheet::open(&s.settings().value, false)?;
    let mut tasks = parse(&sheet.lines);
    let mut reply = json!({"ok":true});
    if r.method == axum::http::Method::POST {
        let item = sheet.change(&tasks, r.arg("action"), &r.body)?;
        tasks = parse(&sheet.lines);
        reply["task"] = json!(item);
        if item.defaulted {
            reply["task"]["due_defaulted"] = true.into()
        }
    }
    reply["warning"] = sync(&tasks).into();
    reply["tasks"] = json!(tasks);
    Ok(reply)
}
pub(super) fn scheduled(s: &Session, id: &str, stamp: &str) -> Result<Option<String>> {
    let _lock = documents::EDIT.lock().map_err(|_| store::storage())?;
    let sheet = Sheet::open(&s.settings().value, false)?;
    let wanted = parse(&sheet.lines)
        .into_iter()
        .find(|t| t.id == id && !t.done && format!("{} {}", t.due, t.reminder) == stamp);
    Ok(wanted.map(|t| t.text))
}
pub(super) fn resync(s: &Session) -> Result<String> {
    let _lock = documents::EDIT.lock().map_err(|_| store::storage())?;
    let sheet = Sheet::open(&s.settings().value, false)?;
    reminders::sync_tasks(&parse(&sheet.lines))
}
fn list(tasks: &[Task], a: &Value) -> String {
    let title = a["title"].as_str().unwrap_or("").trim().to_lowercase();
    let today = Local::now().date_naive().to_string();
    let mut out = Vec::new();
    for item in tasks.iter().filter(|t| {
        (!t.done || a["include_done"] == true)
            && (title.is_empty() || t.text.to_lowercase() == title)
    }) {
        let due = if item.due.is_empty() {
            String::new()
        } else {
            format!(" (due {})", item.due)
        };
        let late = if !item.due.is_empty() && item.due < today && !item.done {
            " [overdue]"
        } else {
            ""
        };
        out.push(format!("{}. {}{}{due}{late} [id: {}, group: {}, priority: {}, repeat: {}, parent: {}, reminder: {}]",out.len()+1,if item.done{"[done] "}else{""},item.text,item.id,item.group,item.priority,item.repeat,item.parent,item.reminder))
    }
    if !out.is_empty() {
        return out.join("\n");
    }
    if title.is_empty() {
        "The to-do list is empty.".into()
    } else {
        format!("No task has the exact title {title:?}.")
    }
}
/// The lines of the notes file that contain `needle`, the newest first.
fn matching(sheet: Sheet, needle: &Value, most: usize) -> Result<Vec<String>> {
    let needle = plain(needle)?.to_lowercase();
    Ok(sheet
        .lines
        .into_iter()
        .rev()
        .filter(|l| !l.trim().is_empty() && l.to_lowercase().contains(&needle))
        .take(most)
        .collect())
}
/// Notes for a phone's page, the newest first, each without its list mark.
pub(super) fn notes(s: &Session, needle: &str, most: usize) -> Result<Vec<String>> {
    let _lock = documents::EDIT.lock().map_err(|_| store::storage())?;
    let sheet = Sheet::open(&s.settings().value, true)?;
    let lines = matching(sheet, &json!(needle), most)?;
    Ok(lines
        .iter()
        .map(|l| {
            l.trim()
                .trim_start_matches(['-', '*', '+'])
                .trim()
                .to_owned()
        })
        .collect())
}
pub(super) fn run(s: &Session, name: &str, a: &Value) -> Result<String> {
    let _lock = documents::EDIT.lock().map_err(|_| store::storage())?;
    super::tools::gate::before_commit()?;
    let notes = matches!(name, "add_note" | "find_notes");
    let mut sheet = Sheet::open(&s.settings().value, notes)?;
    if name == "add_note" {
        let text = plain(&a["text"])?;
        if !(1..=2000).contains(&text.chars().count()) {
            return Err(Fault::invalid("Enter a note up to 2,000 characters."));
        }
        sheet.lines.push(format!(
            "- {} {text}",
            Local::now().format("%Y-%m-%d %H:%M")
        ));
        sheet.commit(name, "Added a note")?;
        return Ok(format!("Noted in {}.", sheet.file.display()));
    }
    if name == "find_notes" {
        let mut matches = matching(sheet, &a["contains"], 60)?;
        matches.reverse();
        return Ok(if matches.is_empty() {
            "No matching note in Happy Bot's notes file. Use file search for other notes.".into()
        } else {
            matches.join("\n")
        });
    }
    let items = parse(&sheet.lines);
    if name == "list_todos" {
        return Ok(list(&items, a));
    }
    let action = if name == "add_todo" {
        "create"
    } else {
        name.trim_end_matches("_todo")
    };
    let task = sheet.change(&items, action, a)?;
    let warning = sync(&parse(&sheet.lines));
    let mut result = format!("{action} task: {} (id: {})", task.text, task.id);
    let visible = |v: &str| {
        if v.is_empty() {
            "none".to_owned()
        } else {
            v.to_owned()
        }
    };
    if matches!(action, "create" | "edit" | "reopen") {
        if a.get("group").is_some() {
            result.push_str(&format!("\nTask list: {}.", visible(&task.group)))
        }
        result.push_str(&format!(
            "\nDue date: {}. Repeat: {}. Reminder time: {}.",
            visible(&task.due),
            task.repeat,
            visible(&task.reminder)
        ));
        if task.defaulted {
            result.push_str("\nNo due date was given, so the first one is today.")
        }
    }
    if !warning.is_empty() {
        result.push('\n');
        result.push_str(&warning)
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn calendar_rollover() {
        let first = date("2028-01-31").unwrap();
        assert_eq!(
            next_date(first, "monthly", first).unwrap().to_string(),
            "2028-02-29"
        );
        assert_eq!(
            next_date(first, "monthly", date("2028-03-01").unwrap())
                .unwrap()
                .to_string(),
            "2028-03-29"
        );
        assert_eq!(
            next_date(first, "weekly", date("2028-02-08").unwrap())
                .unwrap()
                .to_string(),
            "2028-02-14"
        );
        assert!(date("2026-02-29").is_err());
    }
    #[test]
    fn migrate_without_losing_other_text() {
        let mut lines = vec![
            "# Personal".into(),
            "  * [ ]   Wash (due 2028-03-04)".into(),
            "    note".into(),
            "+ [X] finished".into(),
        ];
        let tasks = parse(&lines);
        let first = tasks[0].id.clone();
        assert_eq!(first, parse(&lines)[0].id);
        assert_eq!(tasks[0].due, "2028-03-04");
        update(
            &mut lines,
            &tasks,
            "edit",
            &json!({"id":first,"group":"abc-->","text":"Wash linen"}),
        )
        .unwrap();
        assert_eq!(&lines[0], "# Personal");
        assert_eq!(&lines[2], "    note");
        assert!(lines[1].starts_with("  * [ ]   Wash linen (due 2028-03-04) <!--"));
        assert_eq!(lines[1].matches("-->").count(), 1);
        let read = parse(&lines);
        assert_eq!(read[0].group, "abc-->");
        assert!(read[1].done);
        assert_eq!(first, read[0].id);
        assert!(
            update(&mut lines, &read, "complete", &json!({"item":"linen"}))
                .unwrap()
                .done
        )
    }
}
