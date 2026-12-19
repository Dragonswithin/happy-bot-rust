//! Installed package inventory for `search_software`. Port of the KDE reference's
//! `tools/installed_software.py`.
//!
//! `report` lists installed packages matching a name or a launcher, from every local
//! database that is present, detected independently: pacman, dpkg-query (apt systems), rpm
//! (dnf and zypper systems) and Flatpak. A launcher's owning package is found with the
//! database's own owner query. A local database does not say which repository a copy came
//! from, and the result says so. With `removal` each copy gets the exact removal command for
//! `run_in_terminal`, or the reason none can be given; with `commands` it gets the programs
//! the package installs into the command directories and whether it ships a menu entry.
//!
//! Nothing here installs or removes anything. Removal commands are text for the model to
//! submit through `run_in_terminal`, whose approval card and the external broker govern any
//! privileged change. A database that fails is named as unchecked, never counted as empty.
//! `Report.text` is for the model; `Report.shown` is the user's receipt.
use super::{host, package_commands::removal};
use happy_bot_platform::applications;
use regex::Regex;
use std::{collections::HashSet, sync::LazyLock};

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(super) struct Package {
    pub database: &'static str,
    pub name: String,
    pub version: String,
    pub display: String,
    pub installation: String,
    pub reference: String,
    pub origin: String,
}

pub(super) struct Report {
    pub text: String,
    pub shown: String,
}

pub(super) static NAME: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^[a-zA-Z0-9_+@][a-zA-Z0-9._+:@-]{0,254}$").unwrap());
const FLATPAK_COLUMNS: &str =
    "--columns=application:f,name:f,version:f,installation:f,ref:f,origin:f";

fn package(database: &'static str, name: &str, version: &str) -> Package {
    Package {
        database,
        name: name.into(),
        version: version.into(),
        display: String::new(),
        installation: String::new(),
        reference: String::new(),
        origin: String::new(),
    }
}

pub(super) fn packages(database: &'static str, output: &str) -> Vec<Package> {
    let mut out = Vec::new();
    for line in output.lines() {
        let fields: Vec<&str> = if database == "pacman" {
            line.splitn(2, char::is_whitespace).collect()
        } else {
            line.split('\t').collect()
        };
        match (database, fields.as_slice()) {
            ("pacman", [name, version]) if NAME.is_match(name) => {
                out.push(package(database, name, version.trim()))
            }
            ("dpkg-query", ["installed", name, version]) if NAME.is_match(name) => {
                out.push(package(database, name, version))
            }
            ("rpm", [name, version]) if NAME.is_match(name) => {
                out.push(package(database, name, version))
            }
            ("flatpak", [name, display, version, installation, reference, origin]) => {
                let parts: Vec<&str> = reference
                    .strip_prefix("app/")
                    .unwrap_or(reference)
                    .split('/')
                    .collect();
                if parts.len() == 3 && parts[0] == *name && parts.iter().all(|p| NAME.is_match(p)) {
                    out.push(Package {
                        display: (*display).into(),
                        installation: (*installation).into(),
                        reference: format!("app/{}", parts.join("/")),
                        origin: (*origin).into(),
                        ..package(database, name, version)
                    });
                }
            }
            _ => (),
        }
    }
    out
}

async fn launcher_owners(database: &str, paths: &[String]) -> HashSet<String> {
    let mut owners = HashSet::new();
    let query: &[&str] = match database {
        _ if paths.is_empty() => return owners,
        "pacman" => &["pacman", "-Qqo", "--"],
        "dpkg-query" => &["dpkg-query", "-S", "--"],
        "rpm" => &["rpm", "-qf", "--qf", "%{NAME}.%{ARCH}\\n", "--"],
        _ => return owners,
    };
    let mut args = query.to_vec();
    args.extend(paths.iter().map(String::as_str));
    // A mix of owned and unowned launchers can exit nonzero with valid owners on stdout.
    let out = host::run(&args, 12).await;
    for line in out.stdout.lines() {
        if database == "dpkg-query" {
            if let Some((names, path)) = line.rsplit_once(": ")
                && paths.iter().any(|p| p == path)
            {
                owners.extend(names.split(", ").map(String::from));
            }
        } else {
            owners.insert(line.to_owned());
        }
    }
    owners
}

async fn command_paths(package: &Package) -> String {
    let query = match package.database {
        "pacman" => ["pacman", "-Qlq"],
        "rpm" => ["rpm", "-ql"],
        "dpkg-query" => ["dpkg-query", "-L"],
        _ => return "Host command paths are unavailable for this installation.".into(),
    };
    let out = host::run(&[query[0], query[1], "--", &package.name], 15).await;
    if !out.ok {
        return "Could not read the installed package file list.".into();
    }
    let files: Vec<&str> = out.stdout.lines().collect();
    let entries: Vec<&str> = files
        .iter()
        .copied()
        .filter(|p| p.contains("/share/applications/") && p.ends_with(".desktop"))
        .collect();
    let launcher = if entries.is_empty() {
        "No application menu entry file listed in this package.".to_owned()
    } else {
        format!(
            "Desktop entry files listed: {}",
            entries
                .iter()
                .take(5)
                .copied()
                .collect::<Vec<_>>()
                .join(", ")
        )
    };
    static BIN: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^/(?:usr/)?s?bin/[^/]+$").unwrap());
    let mut paths: Vec<&str> = files.iter().copied().filter(|p| BIN.is_match(p)).collect();
    paths.sort_unstable();
    paths.dedup();
    if paths.is_empty() {
        return format!("No files listed in standard command directories. {launcher}");
    }
    let extra = if paths.len() > 30 {
        format!(" (+{} more)", paths.len() - 30)
    } else {
        String::new()
    };
    format!(
        "Package files in command directories: {}{extra}\n    {launcher}",
        paths
            .iter()
            .take(30)
            .copied()
            .collect::<Vec<_>>()
            .join(", ")
    )
}

/// Local inventory only. A search hit or a desktop ID alone cannot establish installation.
pub(super) async fn report(query: &str, removal_wanted: bool, commands: bool) -> Report {
    let lowered = query.to_lowercase();
    let query = lowered
        .strip_suffix(".desktop")
        .unwrap_or(&lowered)
        .to_owned();
    let catalogue = super::apps::catalogue().await.unwrap_or_default();
    let matches = applications::matching(&query, &catalogue);
    let mut paths: Vec<String> = Vec::new();
    for app in matches.iter().take(20) {
        let path = app.path.to_string_lossy().into_owned();
        if !paths.contains(&path) {
            paths.push(path);
        }
    }
    let exact_launcher = matches.iter().any(|app| {
        let id = app.id.to_lowercase();
        query == app.name.to_lowercase() || query == id.strip_suffix(".desktop").unwrap_or(&id)
    });
    let rpm_format = "%{NAME}.%{ARCH}\\t%{VERSION}-%{RELEASE}\\n";
    let inventory: [(&'static str, Vec<&str>); 4] = [
        ("pacman", vec!["pacman", "-Q"]),
        (
            "dpkg-query",
            vec![
                "dpkg-query",
                "-W",
                "-f=${db:Status-Status}\\t${binary:Package}\\t${Version}\\n",
            ],
        ),
        ("rpm", vec!["rpm", "-qa", "--qf", rpm_format]),
        ("flatpak", vec!["flatpak", "list", "--app", FLATPAK_COLUMNS]),
    ];
    let (mut found, mut errors, mut checked) = (Vec::new(), Vec::new(), Vec::new());
    let mut exact = HashSet::new();
    let words: Vec<&str> = query.split_whitespace().collect();
    for (database, args) in inventory {
        if !host::installed(database) {
            continue;
        }
        let out = host::run(&args, 20).await;
        if !out.ok {
            errors.push(database);
            continue;
        }
        checked.push(database);
        let mut owners = if database == "flatpak" {
            HashSet::new()
        } else {
            launcher_owners(database, &paths).await
        };
        if database == "dpkg-query" {
            let bare: Vec<String> = owners
                .iter()
                .map(|n| n.split(':').next().unwrap_or_default().to_owned())
                .collect();
            owners.extend(bare);
        }
        for package in packages(database, &out.stdout) {
            let searchable = format!("{} {}", package.name, package.display).to_lowercase();
            if !owners.contains(&package.name) && !words.iter().all(|w| searchable.contains(w)) {
                continue;
            }
            let mut name = package.name.to_lowercase();
            if database == "rpm" {
                name = name
                    .rsplit_once('.')
                    .map(|(a, _)| a.to_owned())
                    .unwrap_or_default();
            } else if database == "dpkg-query" {
                name = name.split(':').next().unwrap_or_default().to_owned();
            }
            if exact_launcher && owners.contains(&package.name)
                || [
                    name,
                    package.name.to_lowercase(),
                    package.display.to_lowercase(),
                ]
                .contains(&query)
            {
                exact.insert(package.clone());
            }
            found.push(package);
        }
    }
    let (mut lines, mut visible): (Vec<String>, Vec<String>) = (Vec::new(), Vec::new());
    if !found.is_empty() {
        lines.push("Verified installed packages:".into());
        if removal_wanted && found.len() > 1 {
            lines.push(
                "Resolve which installed copy the user means before removing anything when several fit.".into(),
            );
        }
        if exact.is_empty() {
            lines.push("Only related names matched.".into());
            if removal_wanted {
                lines.push("Confirm the exact package with the user before removal.".into());
            }
        }
        if commands && !exact.is_empty() {
            found.retain(|p| exact.contains(p));
        }
        found.sort_by_key(|p| !exact.contains(p));
        let shelly = host::installed("shelly");
        for package in found.iter().take(15) {
            let source = if package.database == "flatpak" {
                format!(
                    "Flatpak {}, {}{}",
                    package.installation,
                    package.reference,
                    if package.origin.is_empty() {
                        String::new()
                    } else {
                        format!(", origin {}", package.origin)
                    }
                )
            } else {
                package.database.to_owned()
            };
            let display = if package.display.is_empty() {
                String::new()
            } else {
                format!(" ({})", package.display)
            };
            let provenance = if package.database == "flatpak" {
                ""
            } else {
                " — installation source unknown"
            };
            lines.push(format!(
                "  {} {} [{source}]{display}{provenance}",
                package.name, package.version
            ));
            if exact.contains(package) && visible.len() < 3 {
                let recorded = if package.database == "flatpak" {
                    source.clone()
                } else {
                    format!("local {source} database")
                };
                visible.push(format!(
                    "Installed: {} {} [{recorded}]",
                    package.name, package.version
                ));
            }
            if commands {
                lines.push(format!("    {}", command_paths(package).await));
            }
            if removal_wanted {
                let copies = found
                    .iter()
                    .filter(|p| {
                        p.database == package.database
                            && p.name == package.name
                            && p.installation == package.installation
                    })
                    .count();
                lines.push(format!("    {}", removal(package, shelly, copies > 1)));
            }
        }
        if found.iter().any(|p| p.database != "flatpak") {
            lines.push(
                "The bracketed local package manager records the installed version. A matching catalog entry \
                 shows where a copy is available today. Even an identical version does not establish where the \
                 installed copy came from."
                    .into(),
            );
        }
        if found.len() > 15 {
            lines.push(format!(
                "  … {} more. Search with a more specific name.",
                found.len() - 15
            ));
        }
        if exact.is_empty() {
            visible.push("Only related installed package names matched the search.".into());
        } else if exact.len() > visible.len() {
            visible.push(format!(
                "{} additional installed matches.",
                exact.len() - visible.len()
            ));
        }
    } else if !checked.is_empty() {
        lines.push(format!(
            "No matching installed package found in {}.",
            checked.join(", ")
        ));
        visible.push(lines[lines.len() - 1].clone());
    }
    if !errors.is_empty() {
        lines.push(format!(
            "Could not check installed packages in {}.",
            errors.join(", ")
        ));
        visible.push(lines[lines.len() - 1].clone());
    }
    if checked.is_empty() && errors.is_empty() {
        lines.push("No supported local package database was found.".into());
        visible.push(lines[lines.len() - 1].clone());
    }
    Report {
        text: lines.join("\n"),
        shown: visible.join("\n"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn databases_parse_and_removals_are_exact() {
        let pac = packages("pacman", "kate 24.12-1\nbad/name 1\n");
        assert_eq!(pac.len(), 1);
        assert_eq!(pac[0].version, "24.12-1");
        let deb = packages(
            "dpkg-query",
            "installed\tkate:amd64\t4:24\nnot-installed\tx\t1\n",
        );
        assert_eq!(deb[0].name, "kate:amd64");
        assert_eq!(deb.len(), 1);
        let flat = packages(
            "flatpak",
            "org.kde.kate\tKate\t24\tuser\torg.kde.kate/x86_64/stable\tflathub\n\
             org.evil\tE\t1\tuser\tother/x86_64/stable\tflathub\n",
        );
        assert_eq!(flat.len(), 1);
        assert_eq!(flat[0].reference, "app/org.kde.kate/x86_64/stable");
    }
}
