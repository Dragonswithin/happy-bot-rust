//! Read a Git repository: status summary with recent commits, and staged or unstaged patches.
//!
//! Port of `git_summary` and `git_diff` from Happy Bot KDE
//! `tools/developer.py`. `git rev-parse` only resolves the worktree and its
//! metadata folders; every command that inspects files or could consult a
//! repository's helpers (status, log, diff) runs in `sandbox::repository`:
//! everything unshared, only the system folders and the repository mounted
//! read-only, no optional locks, no fsmonitor, no external diff or textconv.
//! On Windows every one of them runs in `sandbox::git`, without network and
//! without a folder it could change, and follows the user's own Git settings.
//! Status is porcelain v2 summarised into branch, upstream, staged, unstaged,
//! untracked and conflicted paths (12 each). A diff is cut at 7500 bytes (3650
//! per side for `both`) with a note to choose a file. Read-only throughout.
use super::{Fault, Result, Value, gate, paths, sandbox};
use crate::session::process;
use std::path::{Path, PathBuf};
use tokio::process::Command;

pub(super) const NAMES: &[&str] = &["git_summary", "git_diff"];
const PATCH_COMMAND: [(&str, &str); 2] = [
    ("Staged", "`git diff --cached` for staged changes"),
    ("Unstaged", "`git diff` for unstaged changes"),
];

const LOCATE: [&str; 5] = [
    "rev-parse",
    "--show-toplevel",
    "--absolute-git-dir",
    "--path-format=absolute",
    "--git-common-dir",
];

/// Git in `root` with its protection. Keep the second value until it has ended.
#[cfg(target_os = "linux")]
fn isolated(arguments: &[&str], root: &Path, dirs: &[PathBuf]) -> Result<(Command, ())> {
    let line = sandbox::repository(&[&["git"], arguments].concat(), root, dirs)?;
    let mut command = Command::new(&line[0]);
    command.args(&line[1..]);
    Ok((command, ()))
}
#[cfg(windows)]
fn isolated(
    arguments: &[&str],
    root: &Path,
    _: &[PathBuf],
) -> Result<(Command, sandbox::Temporary)> {
    sandbox::git(arguments, root)
}
#[cfg(target_os = "linux")]
async fn locate(selected: &Path) -> Result<process::Output> {
    let mut arguments = vec!["-C".as_ref(), selected.as_os_str()];
    arguments.extend(LOCATE.iter().map(std::ffi::OsStr::new));
    gate::outcome("git", &arguments, 10).await
}
#[cfg(windows)]
async fn locate(selected: &Path) -> Result<process::Output> {
    let (mut command, _kept) = isolated(&LOCATE, selected, &[])?;
    let found = process::run(&mut command, &[], 64 * 1024, 20).await?;
    if found.code == Some(crate::session::platform::protection::REFUSED) {
        return Err(Fault::new(
            "unavailable",
            String::from_utf8_lossy(&found.stderr).trim().to_owned(),
        ));
    }
    Ok(found)
}
async fn worktree(selected: &Path) -> Result<(PathBuf, Vec<String>, Vec<PathBuf>)> {
    let location = locate(selected).await?;
    let text = String::from_utf8_lossy(&location.stdout).into_owned();
    let found: Vec<PathBuf> = text.lines().map(PathBuf::from).collect();
    if !location.success || found.len() != 3 {
        return Err(Fault::invalid(format!(
            "{} is not a Git repository with a working tree.",
            selected.display()
        )));
    }
    let base = [
        "--no-optional-locks",
        "--literal-pathspecs",
        "-c",
        "core.fsmonitor=false",
        "-c",
        "core.quotePath=true",
    ]
    .map(String::from)
    .to_vec();
    Ok((found[0].clone(), base, found[1..].to_vec()))
}
async fn git(
    root: &Path,
    base: &[String],
    dirs: &[PathBuf],
    extra: &[&str],
    limit: usize,
) -> Result<(bool, String, bool)> {
    let mut arguments: Vec<&str> = base.iter().map(String::as_str).collect();
    arguments.extend(extra);
    let (mut run, _kept) = isolated(&arguments, root, dirs)?;
    let out = match process::run(&mut run, &[], limit, 20).await {
        Err(e) if e.message.contains("too large") => {
            return Ok((true, String::new(), true));
        }
        other => other?,
    };
    let merged = if out.success {
        out.stdout
    } else {
        [out.stdout, out.stderr].concat()
    };
    Ok((
        out.success,
        String::from_utf8_lossy(&merged).into_owned(),
        false,
    ))
}
fn sections(status: &str) -> (String, bool) {
    let mut branch = std::collections::BTreeMap::new();
    let names = ["Staged", "Unstaged", "Untracked", "Conflicts"];
    let mut groups: Vec<Vec<String>> = vec![vec![]; 4];
    let action = |c: char| match c {
        'A' => "added".into(),
        'M' => "modified".into(),
        'D' => "deleted".into(),
        'R' => "renamed".into(),
        'C' => "copied".into(),
        'T' => "type changed".into(),
        other => other.to_string(),
    };
    for line in status.lines() {
        if let Some(rest) = line.strip_prefix("# branch.") {
            let (key, value) = rest.split_once(' ').unwrap_or((rest, ""));
            branch.insert(key.to_owned(), value.to_owned());
        } else if let Some(path) = line.strip_prefix("? ") {
            groups[2].push(path.to_owned());
        } else if line.starts_with("u ") {
            groups[3].push(line.splitn(11, ' ').nth(10).unwrap_or("").to_owned());
        } else if line.starts_with("1 ") || line.starts_with("2 ") {
            let fields: Vec<&str> = line
                .splitn(if line.starts_with("2 ") { 10 } else { 9 }, ' ')
                .collect();
            let last = fields.last().copied().unwrap_or("");
            let (path, original) = last.split_once('\t').unwrap_or((last, ""));
            for (group, code) in [0, 1]
                .into_iter()
                .zip(fields.get(1).copied().unwrap_or("..").chars())
            {
                if code != '.' {
                    let name = if matches!(code, 'R' | 'C') && !original.is_empty() {
                        format!("{original} -> {path}")
                    } else {
                        path.to_owned()
                    };
                    groups[group].push(format!("{} {name}", action(code)));
                }
            }
        }
    }
    let mut head = branch.get("head").cloned().unwrap_or_default();
    if head == "(detached)" {
        let oid: String = branch
            .get("oid")
            .cloned()
            .unwrap_or_default()
            .chars()
            .take(12)
            .collect();
        head = format!("detached HEAD at {oid}");
    }
    let mut lines = vec![format!("Branch: {head}")];
    if let Some(upstream) = branch.get("upstream") {
        let mut shown = upstream.clone();
        if let Some((ahead, behind)) = branch.get("ab").and_then(|ab| ab.split_once(' ')) {
            shown.push_str(&format!(
                " (ahead {}, behind {})",
                &ahead[1.min(ahead.len())..],
                &behind[1.min(behind.len())..]
            ));
        }
        lines.push(format!("Upstream: {shown}"));
    }
    for (name, entries) in names.iter().zip(&groups) {
        lines.push(format!(
            "{name}: {}",
            if entries.is_empty() {
                "none".into()
            } else {
                entries.len().to_string()
            }
        ));
        for entry in entries.iter().take(12) {
            let cut: String = entry.chars().take(200).collect();
            lines.push(format!(
                "  {cut}{}",
                if entry.chars().count() > 200 {
                    "…"
                } else {
                    ""
                }
            ));
        }
        if entries.len() > 12 {
            lines.push(format!("  … {} more", entries.len() - 12));
        }
    }
    let commands: Vec<&str> = PATCH_COMMAND
        .iter()
        .zip(&groups)
        .filter(|(_, g)| !g.is_empty())
        .map(|((_, c), _)| *c)
        .collect();
    if !commands.is_empty() {
        lines.push("Status counts paths. The changed lines and values are in the patches.".into());
        lines.push(format!(
            "For manual inspection in the project folder, run {}.",
            commands.join(" and ")
        ));
    }
    (
        lines.join("\n"),
        branch.get("oid").is_some_and(|o| o != "(initial)"),
    )
}
fn selected(ws: &str, args: &Value) -> Result<PathBuf> {
    let raw = args["repository"]
        .as_str()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or(".");
    let path = paths::path(ws, raw).map_err(|e| {
        if e.code == "denied" {
            e
        } else {
            Fault::invalid("Choose a project folder or give the path to the Git repository.")
        }
    })?;
    paths::checked(&path, true)?;
    if !path.is_dir() {
        return Err(Fault::invalid(format!(
            "{} is not a folder",
            path.display()
        )));
    }
    Ok(path)
}
async fn summary(ws: &str, args: &Value) -> Result<String> {
    let (root, base, dirs) = worktree(&selected(ws, args)?).await?;
    let (ok, status, _) = git(
        &root,
        &base,
        &dirs,
        &[
            "status",
            "--porcelain=v2",
            "--branch",
            "--ahead-behind",
            "--untracked-files=all",
        ],
        4 << 20,
    )
    .await?;
    if !ok {
        let text = status.trim();
        return Err(Fault::failed(if text.is_empty() {
            "Git could not read the working tree status."
        } else {
            text
        }));
    }
    let (summary, commits) = sections(&status);
    let today = args["today"] == true;
    let mut history = "none".to_owned();
    if commits {
        let since: &[&str] = if today {
            &["--since=midnight"]
        } else {
            &["-n", "10"]
        };
        let mut extra = vec![
            "log",
            "--no-patch",
            "--no-show-signature",
            "--date=short",
            "--pretty=%h %ad %s",
        ];
        extra.extend(since);
        let (ok, log, _) = git(&root, &base, &dirs, &extra, 1 << 20).await?;
        history = if !ok {
            "Could not read the commit log.".into()
        } else if log.trim().is_empty() {
            "none".into()
        } else {
            log.trim().to_owned()
        };
    }
    Ok(format!(
        "{summary}\nCommits{}:\n{history}",
        if today { " today" } else { "" }
    ))
}
async fn diff(ws: &str, args: &Value) -> Result<String> {
    let chosen = selected(ws, args)?;
    let (root, base, dirs) = worktree(&chosen).await?;
    let scope = args["scope"].as_str().unwrap_or("unstaged");
    let file = args["file"].as_str();
    if let Some(file) = args.get("file").filter(|f| !f.is_null()) {
        let file = file.as_str().filter(|f| {
            !f.is_empty()
                && !Path::new(f).is_absolute()
                && !Path::new(f)
                    .components()
                    .any(|c| c == std::path::Component::ParentDir)
        });
        let file =
            file.ok_or_else(|| Fault::invalid("Give a file relative to the repository root."))?;
        paths::checked(&root.join(file), false)?;
    }
    let sides: &[&str] = if scope == "both" {
        &["staged", "unstaged"]
    } else {
        &[scope][..]
    };
    let limit = if scope == "both" { 3650 } else { 7500 };
    let (mut parts, mut seen) = (vec![], vec![]);
    for side in sides {
        let mut extra = vec![
            "diff",
            "--no-color",
            "--no-ext-diff",
            "--no-textconv",
            "--ignore-submodules=all",
        ];
        if scope == "both" {
            extra.push("--unified=0");
        }
        if *side == "staged" {
            extra.push("--cached");
        }
        extra.push("--");
        extra.extend(file);
        let (ok, mut patch, cut) = git(&root, &base, &dirs, &extra, 8 << 20).await?;
        if !ok {
            let text = patch.trim();
            return Err(Fault::failed(if text.is_empty() {
                "Git could not finish reading the diff."
            } else {
                text
            }));
        }
        if cut || patch.len() > limit {
            let mut end = limit.min(patch.len());
            while !patch.is_char_boundary(end) {
                end -= 1;
            }
            patch.truncate(end);
            patch.push_str("\n[Diff truncated. Choose a file for a narrower diff.]");
        }
        let patch = patch.trim_end_matches('\n');
        let heading = if *side == "staged" {
            "Staged changes (HEAD to index)"
        } else {
            "Unstaged changes (index to working tree)"
        };
        parts.push(format!(
            "{heading}:\n{}",
            if patch.is_empty() {
                format!("No {side} changes to tracked files.")
            } else {
                patch.to_owned()
            }
        ));
        let mut label = side.to_string();
        label[..1].make_ascii_uppercase();
        seen.push(format!(
            "{label}: {}",
            if patch.is_empty() {
                "no changes"
            } else {
                "changes found"
            }
        ));
    }
    if scope != "both" {
        let other = if scope == "staged" {
            PATCH_COMMAND[1].1
        } else {
            PATCH_COMMAND[0].1
        };
        parts.push(format!("Only the {scope} patch was read. Lines prefixed with a space are unchanged context. In the project folder, run {other}."));
    }
    Ok(parts.join("\n\n"))
}
pub(super) async fn run(ws: &str, name: &str, args: &Value) -> Result<String> {
    let text = if name == "git_summary" {
        summary(ws, args).await?
    } else {
        diff(ws, args).await?
    };
    Ok(gate::shorten(text))
}

#[cfg(test)]
mod tests {
    use super::sections;

    #[test]
    fn porcelain_status_is_summarised() {
        let status = "# branch.oid abc\n# branch.head main\n# branch.upstream origin/main\n# branch.ab +2 -1\n1 M. N... 100644 100644 100644 a b notes.txt\n1 .M N... 100644 100644 100644 a b src/main.rs\n2 R. N... 100644 100644 100644 a b R100 new name.txt\told.txt\n? scratch.txt\n";
        let (text, commits) = sections(status);
        assert!(commits);
        assert!(
            text.contains("Upstream: origin/main (ahead 2, behind 1)"),
            "{text}"
        );
        assert!(
            text.contains("Staged: 2\n  modified notes.txt\n  renamed old.txt -> new name.txt"),
            "{text}"
        );
        assert!(text.contains("Untracked: 1\n  scratch.txt"));
        assert!(text.contains(
            "`git diff --cached` for staged changes and `git diff` for unstaged changes"
        ));
    }
}
