//! `search_software`: one lookup across installed copies and every software source. Port of
//! the KDE reference's `tools/software.py` search.
//!
//! The installed inventory comes from `inventory::report` (pacman, dpkg-query, rpm and
//! Flatpak, each detected independently). Available software comes from the distribution
//! repositories (`pacman -Ss`), the AUR (`yay -Ss --aur`) and every configured Flatpak remote
//! (`flatpak search`); each hit is labelled with its source and installed ones are named first.
//! A source that could not be asked is reported as unchecked, never as "no match".
//!
//! `operation` selects how much is returned: `inspect` (facts), `install` (install commands),
//! `remove` (the installed copy's removal command) and `commands` (the programs a package
//! installs). Every command is text for `run_in_terminal`, whose approval card and the external
//! broker govern a privileged change. This tool only reads, and never runs a package manager in
//! a mode that changes the system. `cached_distribution_only` reads the synced catalogue for one
//! exact name without contacting online sources. The reply has model text and a shorter user
//! receipt (`Reply.shown`).
use super::{Fault, Result, Value, host, inventory, package_commands};
use regex::Regex;
use std::sync::LazyLock;

pub(super) struct Reply {
    pub text: String,
    pub shown: String,
}

pub(super) const NAMES: &[&str] = &["search_software"];
const MAX_HITS: usize = 15;
const PACKAGE_ACTION: &str = "For a requested install or removal, submit the matching command with run_in_terminal \
once the target and source are clear. Submitting a system installation or removal opens its approval card. When the \
user asks to approve the change, use that card. If they decline, stop.";
const SHELLY_INSTALLS: &str = "Install with Shelly, the user's package manager, through run_in_terminal: shelly \
install standard NAME (distribution repositories), shelly install aur NAME (AUR), shelly install flatpak APP_ID \
(Flatpak). Use and show these, not pacman, yay or flatpak commands.";
static INSTALLED: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)[\[(]installed[^\])]*[\])]").unwrap());
static PACKAGE_NAME: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^[a-zA-Z0-9_@+][a-zA-Z0-9._@+-]{0,254}$").unwrap());

fn mark(rest: &str) -> &'static str {
    if INSTALLED.is_match(rest) {
        " [installed]"
    } else {
        ""
    }
}

fn cut(text: &str, n: usize) -> String {
    text.chars().take(n).collect()
}

/// Ask one catalogue. Returns its output and a warning ("" when it answered cleanly).
async fn catalogue(
    args: &[&str],
    source: &str,
    seconds: u64,
    empty: Option<i32>,
) -> (String, String) {
    if !host::installed(args[0]) {
        return (
            String::new(),
            format!("Could not check {source}: {} is unavailable.", args[0]),
        );
    }
    let out = host::run(args, seconds).await;
    let diagnostics = cut(
        &out.stderr.split_whitespace().collect::<Vec<_>>().join(" "),
        160,
    );
    if !out.ok {
        // pacman -Ss exits 1 with no output for an empty search.
        if empty.is_some()
            && out.code == empty
            && diagnostics.is_empty()
            && out.stdout.trim().is_empty()
        {
            return (String::new(), String::new());
        }
        let why = if diagnostics.is_empty() {
            "the catalogue query failed.".to_owned()
        } else {
            diagnostics
        };
        return (String::new(), format!("Could not check {source}: {why}"));
    }
    let warning = if diagnostics.is_empty() {
        String::new()
    } else {
        format!("Could not verify all {source}: {diagnostics}")
    };
    (out.stdout, warning)
}

fn section(
    title: &str,
    mut entries: Vec<String>,
    warning: &str,
    visible: &mut Vec<String>,
) -> String {
    if !warning.is_empty() {
        entries.push(format!("  {warning}"));
        visible.push(warning.to_owned());
    }
    format!(
        "{title}:\n{}",
        if entries.is_empty() {
            "  none".to_owned()
        } else {
            entries.join("\n")
        }
    )
}

fn scope(args: &Value) -> &'static str {
    if matches!(args["operation"].as_str(), Some("remove" | "commands"))
        || args["installed_only"] == true
    {
        "installed"
    } else if args["cached_distribution_only"] == true {
        "distribution"
    } else {
        "combined"
    }
}

pub(super) async fn search(args: &Value) -> Result<Reply> {
    static QUERY: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^[\w+@][\w .+:@-]*$").unwrap());
    let query = args["query"].as_str().unwrap_or_default().trim();
    // The length is checked apart: a bounded Unicode class would build a very large automaton.
    if query.is_empty() || query.chars().count() > 255 || !QUERY.is_match(query) {
        return Err(Fault::failed("'query' must be a short name to search for"));
    }
    let scope = scope(args);
    let operation = args["operation"].as_str().unwrap_or("inspect");
    if operation == "commands" {
        let local = inventory::report(query, false, true).await;
        return Ok(Reply {
            text: local.text,
            shown: local.shown,
        });
    }
    if !matches!(operation, "inspect" | "install" | "remove") {
        return Err(Fault::failed(
            "Choose inspect, commands, install or remove for operation.",
        ));
    }
    let hint = if operation == "inspect" {
        String::new()
    } else {
        format!(" {PACKAGE_ACTION}")
    };
    let local = inventory::report(query, operation == "remove", false).await;
    if scope == "installed" {
        let note = "Repository availability was not checked.";
        let shown = format!("Package: {query}\n{}\n{note}", local.shown);
        if operation == "remove" {
            return Ok(Reply {
                text: format!("{}\n{PACKAGE_ACTION}", local.text),
                shown,
            });
        }
        return Ok(Reply {
            text: format!(
                "{}\n{note} If the user also asks whether this package is available to install, call search_software \
                 again with the same query and installed_only=false before answering. For an installed-only \
                 question, report the local result.{hint}",
                local.text
            ),
            shown,
        });
    }
    let mut sections = vec![local.text.clone()];
    if !hint.is_empty() {
        sections.push(PACKAGE_ACTION.into());
    }
    let mut installed: Vec<String> = Vec::new();
    let mut visible = vec![local.shown.clone()];
    let cached = scope == "distribution";
    let folded = query.to_lowercase();
    let pattern = if cached {
        format!("^{}$", regex::escape(query))
    } else {
        query.to_owned()
    };
    let (output, mut repo_warning) = catalogue(
        &["pacman", "-Ss", &pattern],
        "distribution repositories",
        60,
        Some(1),
    )
    .await;
    static REPO: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?m)^(\S+)/(\S+) (\S+)(.*)\n\s+(.*)$").unwrap());
    let mut repo: Vec<[String; 5]> = REPO
        .captures_iter(&output)
        .map(|c| std::array::from_fn(|i| c[i + 1].to_owned()))
        .collect();
    if !output.trim().is_empty() && repo.is_empty() && repo_warning.is_empty() {
        repo_warning =
            "Could not check distribution repositories: the package manager returned an unrecognized response.".into();
    }
    repo.sort_by_key(|row| row[1].to_lowercase() != folded);
    if cached {
        repo.retain(|row| row[1].to_lowercase() == folded);
    }
    installed.extend(
        repo.iter()
            .filter(|r| INSTALLED.is_match(&r[3]))
            .map(|r| r[1].clone()),
    );
    let shelly = host::installed("shelly");
    let command = package_commands::install_prefix(shelly);
    let mut repo_lines = Vec::new();
    for [repository, name, version, rest, description] in repo.iter().take(MAX_HITS) {
        let marked = mark(rest);
        repo_lines.push(format!(
            "  {name} {version} [{repository}]{marked} - {}",
            cut(description, 100)
        ));
        if operation == "install"
            && !command.is_empty()
            && marked.is_empty()
            && PACKAGE_NAME.is_match(name)
            && PACKAGE_NAME.is_match(repository)
        {
            // pacman resolves a unique name; qualify it when another repository has it too.
            let mut target = name.clone();
            if repo.iter().filter(|r| r[1] == *name).count() > 1 {
                if shelly {
                    continue;
                }
                target = format!("{repository}/{name}");
            }
            let mut words = command.clone();
            words.push(target);
            repo_lines.push(format!(
                "    Install command for run_in_terminal: {}",
                package_commands::shell_join(&words)
            ));
        }
    }
    let exact_repo: Vec<String> = repo
        .iter()
        .filter(|r| r[1].to_lowercase() == folded)
        .map(|r| format!("{} {} [{}]", r[1], r[2], r[0]))
        .collect();
    if !exact_repo.is_empty() {
        visible.push(format!(
            "Available in distribution repositories: {}",
            exact_repo
                .iter()
                .take(3)
                .cloned()
                .collect::<Vec<_>>()
                .join(", ")
        ));
        visible.push(format!(
            "Catalog description ({}): {}",
            repo[0][0],
            cut(repo[0][4].trim(), 240)
        ));
    } else if !repo.is_empty() {
        let note =
            "Related packages matched the search. No exact distribution package name was verified.";
        repo_lines.push(format!("  {note}"));
        visible.push(note.into());
    } else if repo_warning.is_empty() {
        visible.push("No matching package in the distribution repositories.".into());
    }
    sections.push(section(
        "Distribution repositories",
        repo_lines,
        &repo_warning,
        &mut visible,
    ));
    if cached {
        let note = "Checked the locally cached distribution catalog only. Online software sources were not searched.";
        sections.push(note.into());
        visible.insert(0, format!("Package: {query}"));
        visible.push(note.into());
        return Ok(Reply {
            text: sections.join("\n"),
            shown: visible.join("\n"),
        });
    }
    let (output, mut aur_warning) =
        catalogue(&["yay", "-Ss", "--aur", query], "AUR results", 90, None).await;
    static AUR: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?m)^aur/(\S+) (\S+)(.*)\n\s+(.*)$").unwrap());
    let aur: Vec<[String; 4]> = AUR
        .captures_iter(&output)
        .map(|c| std::array::from_fn(|i| c[i + 1].to_owned()))
        .collect();
    if !output.trim().is_empty() && aur.is_empty() && aur_warning.is_empty() {
        aur_warning = "Could not check AUR results: yay returned an unrecognized response.".into();
    }
    installed.extend(
        aur.iter()
            .filter(|r| INSTALLED.is_match(&r[2]))
            .map(|r| r[0].clone()),
    );
    let exact_aur: Vec<String> = aur
        .iter()
        .filter(|r| r[0].to_lowercase() == folded)
        .map(|r| format!("Available in the AUR: {} {}", r[0], r[1]))
        .collect();
    if !aur.is_empty() {
        if exact_aur.is_empty() {
            visible.push(format!("Related AUR results: {}.", aur.len()));
        } else {
            visible.extend(exact_aur.iter().take(3).cloned());
            let row = aur
                .iter()
                .find(|r| r[0].to_lowercase() == folded)
                .unwrap_or(&aur[0]);
            visible.push(format!(
                "Catalog description (AUR): {}",
                cut(row[3].trim(), 240)
            ));
        }
    } else if aur_warning.is_empty() {
        visible.push("No matching package in the AUR.".into());
    }
    let aur_lines = aur
        .iter()
        .take(MAX_HITS)
        .map(|[name, version, rest, description]| {
            format!(
                "  {name} {version}{} - {}",
                mark(rest),
                cut(description, 100)
            )
        })
        .collect();
    sections.push(section(
        "AUR (community; prefer names ending in -bin for pre-built)",
        aur_lines,
        &aur_warning,
        &mut visible,
    ));
    let (flatpaks, mut flatpak_warning) = catalogue(
        &[
            "flatpak",
            "search",
            "--columns=name,application,remotes",
            query,
        ],
        "Flatpak remotes",
        60,
        None,
    )
    .await;
    let rows: Vec<Vec<&str>> = flatpaks
        .lines()
        .map(|l| l.split('\t').collect::<Vec<_>>())
        .filter(|r| r.len() >= 3)
        .collect();
    if rows.is_empty()
        && flatpak_warning.is_empty()
        && !matches!(flatpaks.trim(), "" | "No matches found")
    {
        flatpak_warning =
            "Could not check Flatpak remotes: Flatpak returned an unrecognized response.".into();
    }
    let mut have: Vec<String> = Vec::new();
    if !rows.is_empty() {
        let (ids, warning) = catalogue(
            &["flatpak", "list", "--app", "--columns=application"],
            "installed Flatpak IDs",
            60,
            None,
        )
        .await;
        have.extend(ids.split_whitespace().map(String::from));
        if !warning.is_empty() {
            sections.push(warning.clone());
            visible.push(warning);
        }
    }
    let has = |id: &str| have.iter().any(|h| h == id);
    installed.extend(rows.iter().filter(|r| has(r[1])).map(|r| r[1].to_owned()));
    let exact_flatpak: Vec<String> = rows
        .iter()
        .filter(|r| r[0].to_lowercase() == folded || r[1].to_lowercase() == folded)
        .map(|r| format!("Available as a Flatpak: {} from {}", r[1], r[2]))
        .collect();
    if !rows.is_empty() {
        if exact_flatpak.is_empty() {
            visible.push(format!("Related Flatpak results: {}.", rows.len()));
        } else {
            visible.extend(exact_flatpak.into_iter().take(3));
        }
    } else if flatpak_warning.is_empty() {
        visible.push("No matching package in the configured Flatpak remotes.".into());
    }
    let flatpak_lines = rows
        .iter()
        .take(MAX_HITS)
        .map(|r| {
            format!(
                "  {} [{}] from {}{}",
                r[0],
                r[1],
                r[2],
                if has(r[1]) { " [installed]" } else { "" }
            )
        })
        .collect();
    sections.push(section(
        "Flatpak (all configured remotes)",
        flatpak_lines,
        &flatpak_warning,
        &mut visible,
    ));
    if operation == "install" && shelly {
        sections.push(SHELLY_INSTALLS.into());
    }
    if !installed.is_empty() {
        let mut unique: Vec<String> = Vec::new();
        for name in installed {
            if !unique.contains(&name) {
                unique.push(name);
            }
        }
        sections.insert(0, format!("Already installed: {}", unique.join(", ")));
    }
    visible.insert(0, format!("Package: {query}"));
    Ok(Reply {
        text: sections.join("\n"),
        shown: visible.join("\n"),
    })
}
