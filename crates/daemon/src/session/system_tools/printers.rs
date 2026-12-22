//! Printers and print jobs through CUPS, ported from Happy Bot KDE
//! `tools/devices.py`.
//!
//! `printers` combines `lpstat -p -d` with the waiting jobs of
//! `lpstat -l -o`, labelled by `happy_bot_platform::devices::print_jobs`.
//! `printer_action` makes a printer the user's default with `lpoptions -d`
//! and confirms it with `lpstat -d`, or cancels one job (or all of the
//! user's jobs) with `cancel` and confirms the job (or every job the user
//! owns) left the queue.
use super::{Fault, Result, Value, checked, launch};
use happy_bot_platform::devices;

pub(super) const NAMES: &[&str] = &["printers", "printer_action"];

async fn list() -> Result<String> {
    if crate::session::platform::files::program("lpstat").is_none() {
        return Err(Fault::new(
            "unavailable",
            "Printing (CUPS) is not installed.",
        ));
    }
    let listing = launch("lpstat", &["-p", "-d"], &[], 10).await?;
    let text = format!("{}{}", listing.stdout, listing.stderr)
        .trim()
        .to_owned();
    if text.is_empty() || text.contains("No destinations added") {
        return Ok("No printers are set up. They are added in System Settings, Printers.".into());
    }
    let queue = launch("lpstat", &["-l", "-o"], &[], 10).await?;
    if !queue.ok {
        let said = queue.stderr.trim();
        return Ok(format!(
            "{text}\nCould not read waiting print jobs: {}",
            if said.is_empty() {
                "lpstat failed."
            } else {
                said
            }
        ));
    }
    let jobs = queue.stdout.trim();
    if jobs.is_empty() {
        return Ok(format!("{text}\nNo print jobs are waiting."));
    }
    Ok(format!(
        "{text}\nPrint jobs waiting:\n{}",
        devices::print_jobs(jobs)
    ))
}
/// The queue's `(job ID, owner)` pairs, from the first columns of `lpstat -o`.
async fn jobs() -> Result<Vec<(String, String)>> {
    Ok(checked("lpstat", &["-o"], 10)
        .await?
        .lines()
        .filter(|l| !l.starts_with(char::is_whitespace))
        .filter_map(|l| {
            let mut words = l.split_whitespace();
            Some((
                words.next()?.to_owned(),
                words.next().unwrap_or_default().to_owned(),
            ))
        })
        .collect())
}
async fn action(args: &Value) -> Result<String> {
    match args["action"].as_str() {
        Some("set_default") => {
            let name = args["printer"].as_str().unwrap_or_default().trim();
            if name.is_empty() {
                return Err(Fault::invalid("'printer' is required."));
            }
            checked("lpoptions", &["-d", name], 20).await?;
            let now = checked("lpstat", &["-d"], 10).await.unwrap_or_default();
            let current = now.rsplit_once(':').map_or("", |(_, v)| v.trim());
            if current != name {
                return Err(Fault::failed(format!(
                    "lpoptions answered, but the default printer reads {}.",
                    if current.is_empty() {
                        "nothing"
                    } else {
                        current
                    }
                )));
            }
            Ok(format!("{name} is now your default printer."))
        }
        Some("cancel_job") => {
            let job = args["job"].as_str().unwrap_or_default().trim();
            if job.is_empty() {
                return Err(Fault::invalid(
                    "'job' is required: the job id from printers, or 'all'.",
                ));
            }
            let all = job == "all";
            let target = if all { "-a" } else { job };
            checked("cancel", &[target], 20).await?;
            let left = jobs().await?;
            let me = crate::session::platform::username();
            let waiting = left
                .iter()
                .any(|(id, owner)| if all { *owner == me } else { id == job });
            if waiting {
                return Err(Fault::failed(
                    "cancel answered, but the job is still waiting.",
                ));
            }
            Ok(if all {
                "Cancelled every print job.".into()
            } else {
                format!("Cancelled print job {job}.")
            })
        }
        _ => Err(Fault::invalid(
            "'action' must be set_default or cancel_job.",
        )),
    }
}

pub(super) async fn run(name: &str, args: &Value) -> Result<String> {
    match name {
        "printers" => list().await,
        _ => action(args).await,
    }
}
