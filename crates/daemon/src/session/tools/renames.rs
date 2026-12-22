//! `rename_paths`: rename or move several items in one call, after the user has seen the whole list.
//!
//! Port of Happy Bot KDE `tools/rename_list.py`. The model gives every
//! `{source, destination}` pair. `assess` checks the list as a whole before
//! approval (`check`): every source exists, no item is listed twice, no two
//! items get the same new name, no destination exists or is another source
//! (a chain or swap would depend on the order) and none lands in a trash
//! folder. Two or more pairs, or any system path, are `danger`, so the gate
//! always asks; the approval card's summary lists the first four as the
//! reference does, and its reason carries the complete resolved list of old
//! and new paths so the preview is never partial. `run` checks the list again
//! (the folder may have changed while the user decided) and performs each move
//! through `moves::relocate`, so each is journalled for undo. A failure part
//! way reports what was renamed before it.
use super::{
    Fault, Result, Value,
    gate::{self, Assessment},
    paths,
};
use std::path::PathBuf;

pub(super) const NAMES: &[&str] = &["rename_paths"];
const MAX_RENAMES: usize = 200;
const CARD_RENAMES: usize = 4;

fn pairs(ws: &str, args: &Value) -> Result<Vec<(PathBuf, PathBuf)>> {
    let list = args["renames"]
        .as_array()
        .filter(|l| !l.is_empty())
        .ok_or_else(|| Fault::invalid("'renames' must be a list of {source, destination} pairs"))?;
    if list.len() > MAX_RENAMES {
        return Err(Fault::invalid(format!(
            "give at most {MAX_RENAMES} renames in one call"
        )));
    }
    list.iter()
        .map(|item| {
            let (Some(source), Some(destination)) =
                (item["source"].as_str(), item["destination"].as_str())
            else {
                return Err(Fault::invalid(
                    "each rename must be an object with 'source' and 'destination'",
                ));
            };
            let source = paths::path(ws, source)?;
            let landing = paths::landing(&source, &paths::path(ws, destination)?);
            Ok((source, landing))
        })
        .collect()
}
fn check(list: &[(PathBuf, PathBuf)]) -> Result<()> {
    // Windows names the same file in any case of letters.
    let same = |a: &PathBuf, b: &PathBuf| a == b || paths::recased(a, b);
    let twice = |(at, (source, _)): (usize, &(PathBuf, PathBuf))| {
        list[..at].iter().any(|(s, _)| same(s, source))
    };
    if list.iter().enumerate().any(twice) {
        return Err(Fault::invalid(
            "a file is listed twice. Give each file once.",
        ));
    }
    for (at, (source, landing)) in list.iter().enumerate() {
        let (s, l) = (source.display(), landing.display());
        let problem = if !paths::present(source) {
            format!("{s} does not exist. Check the folder with list_directory.")
        } else if landing == source {
            format!("{s} already has that name. Leave it out of the list.")
        } else if list[..at].iter().any(|(_, l)| same(l, landing)) {
            format!("two files would both become {l}. Give each a different name.")
        } else if list.iter().any(|(s, _)| same(s, landing) && s != source) {
            format!(
                "{l} is also renamed in this list. Rename in two steps, through a temporary name."
            )
        } else if paths::present(landing) && !paths::recased(source, landing) {
            format!("{l} already exists. Choose a name that is not taken.")
        } else if paths::in_trash(landing) {
            format!("{l} {}", super::moves::TRASH_BY_MOVE)
        } else {
            continue;
        };
        return Err(Fault::invalid(problem));
    }
    Ok(())
}
fn line(source: &std::path::Path, landing: &std::path::Path, full: bool) -> String {
    let name = |p: &std::path::Path| {
        p.file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned()
    };
    if full {
        format!("{} → {}", source.display(), landing.display())
    } else if landing.parent() == source.parent() {
        format!("{} → {}", name(source), name(landing))
    } else {
        format!("{} → {}", name(source), landing.display())
    }
}
pub(super) fn assess(ws: &str, args: &Value) -> Result<Assessment> {
    let list = pairs(ws, args)?;
    check(&list)?;
    let mut judged = list
        .iter()
        .find_map(|(s, l)| paths::system_reason(l).or_else(|| paths::system_reason(s)))
        .map(Assessment::danger)
        .unwrap_or_else(|| {
            if list.len() > 1 {
                Assessment::danger(format!("renames or moves {} files at once", list.len()))
            } else {
                Assessment::new("change")
            }
        });
    let preview: Vec<_> = list.iter().map(|(s, l)| line(s, l, true)).collect();
    judged.reason = format!("{}\nEvery change:\n{}", judged.reason, preview.join("\n"))
        .trim_start()
        .to_owned();
    let folder = list[0].0.parent();
    let place = if list.iter().all(|(s, _)| s.parent() == folder) {
        format!(
            " in {}",
            folder.unwrap_or(std::path::Path::new("/")).display()
        )
    } else {
        String::new()
    };
    let mut lines = vec![format!(
        "Rename {} file{}{place}:",
        list.len(),
        if list.len() == 1 { "" } else { "s" }
    )];
    lines.extend(
        list.iter()
            .take(CARD_RENAMES)
            .map(|(s, l)| line(s, l, false)),
    );
    if list.len() > CARD_RENAMES {
        lines.push(format!("…and {} more", list.len() - CARD_RENAMES));
    }
    judged.summary = lines.join("\n");
    Ok(judged)
}
pub(super) async fn run(ws: &str, args: &Value) -> Result<String> {
    let (ws, args) = (ws.to_owned(), args.clone());
    gate::commit(move || {
        let list = pairs(&ws, &args)?;
        check(&list)?;
        let mut done = vec![];
        for (source, landing) in &list {
            if let Err(e) = super::moves::relocate(source, landing, false, true, None) {
                let before = if done.is_empty() {
                    "nothing".into()
                } else {
                    done.join("; ")
                };
                return Err(Fault::new(
                    e.code,
                    format!(
                        "stopped at {}: {}. Renamed before that: {before}.",
                        source.file_name().unwrap_or_default().to_string_lossy(),
                        e.message
                    ),
                ));
            }
            done.push(line(source, landing, false));
        }
        Ok(format!(
            "Renamed {} files:\n{}",
            done.len(),
            done.join("\n")
        ))
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::fs;

    #[test]
    fn lists_are_checked_whole_and_previewed_completely() {
        let dir = tempfile::tempdir().unwrap();
        let ws = dir.path().to_str().unwrap();
        for n in 0..6 {
            fs::write(dir.path().join(format!("shot-{n}.png")), "x").unwrap();
        }
        let renames: Vec<_> = (0..6)
            .map(|n| json!({"source":format!("shot-{n}.png"),"destination":format!("2026-0{n}.png")}))
            .collect();
        let judged = assess(ws, &json!({"renames":renames})).unwrap();
        assert_eq!(judged.risk, "danger");
        assert!(judged.summary.contains("…and 2 more"), "{}", judged.summary);
        assert_eq!(judged.reason.matches(" → ").count(), 6);
        let swap = json!({"renames":[{"source":"shot-0.png","destination":"shot-1.png"},{"source":"shot-1.png","destination":"shot-0.png"}]});
        assert!(assess(ws, &swap).is_err());
        let twice = json!({"renames":[{"source":"shot-0.png","destination":"a.png"},{"source":"shot-1.png","destination":"a.png"}]});
        assert!(
            assess(ws, &twice)
                .err()
                .unwrap()
                .message
                .contains("both become")
        );
        let one = json!({"renames":[{"source":"shot-0.png","destination":"a.png"}]});
        assert_eq!(assess(ws, &one).unwrap().risk, "change");
    }
}
