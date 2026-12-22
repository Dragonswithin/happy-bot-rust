//! Package command text for `run_in_terminal`. Port of the command builders in the KDE
//! reference's `tools/software.py` and `tools/installed_software.py`.
//!
//! `removal` gives the exact interactive command that removes one installed copy, or the
//! reason none can be given (ambiguous copies, unverifiable Flatpak scope, no package manager,
//! no `sudo`). `install_prefix` starts a distribution install command. Shelly, when installed,
//! is preferred because it is the user's own package manager. `shell_join` quotes words like
//! Python's `shlex.join`.
//!
//! These functions only build text. Nothing here runs a package manager or elevates
//! privileges: the model submits the text through `run_in_terminal`, where the user approves it
//! and any privileged step goes through the external broker.
use super::{
    host,
    inventory::{self, Package},
};

fn sudo_prefix(words: &mut Vec<String>) -> Option<&'static str> {
    if nix::unistd::geteuid().is_root() {
        return None;
    }
    if !host::installed("sudo") {
        return Some("Administrative access is required and sudo is unavailable.");
    }
    words.insert(0, "sudo".into());
    None
}

/// An interactive command for this exact installed copy, or why none can be given.
pub(super) fn removal(package: &Package, shelly: bool, duplicates: bool) -> String {
    let mut words: Vec<String>;
    if package.database == "flatpak" {
        let scope = package.installation.as_str();
        if !matches!(scope, "user" | "system") && !inventory::NAME.is_match(scope) {
            return "The installation scope could not be verified.".into();
        }
        let option = if matches!(scope, "user" | "system") {
            format!("--{scope}")
        } else {
            format!("--installation={scope}")
        };
        words = if shelly {
            if !matches!(scope, "user" | "system") || duplicates {
                return "Shelly cannot select this exact installation or ref. Confirm a scoped Flatpak removal \
                        separately."
                    .into();
            }
            vec![
                "shelly".into(),
                "remove".into(),
                "flatpak".into(),
                package.name.clone(),
                option,
            ]
        } else {
            vec![
                "flatpak".into(),
                "uninstall".into(),
                option,
                package.reference.clone(),
            ]
        };
    } else {
        if duplicates {
            return "Multiple installed versions share this package name. Select an exact version before removal."
                .into();
        }
        if package.database == "pacman" && shelly {
            words = vec![
                "shelly".into(),
                "remove".into(),
                "standard".into(),
                package.name.clone(),
            ];
        } else {
            words = if package.database == "pacman" {
                vec!["pacman".into(), "-R".into(), package.name.clone()]
            } else {
                let choices: &[&str] = if package.database == "dpkg-query" {
                    &["apt-get", "apt"]
                } else {
                    &["dnf", "dnf5", "zypper"]
                };
                let Some(manager) = choices.iter().find(|c| host::installed(c)) else {
                    return "No supported removal command is available for this package database."
                        .into();
                };
                vec![(*manager).into(), "remove".into(), package.name.clone()]
            };
            if let Some(problem) = sudo_prefix(&mut words) {
                return problem.into();
            }
        }
    }
    format!("Remove via run_in_terminal: {}", shell_join(&words))
}

/// `shlex.join`: quote each word that is not made only of safe characters.
pub(super) fn shell_join(words: &[String]) -> String {
    words
        .iter()
        .map(|w| {
            if !w.is_empty()
                && w.bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"@%+=:,./-_".contains(&b))
            {
                w.clone()
            } else {
                format!("'{}'", w.replace('\'', "'\"'\"'"))
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// The start of an install command for a distribution package, or empty when none can run.
pub(super) fn install_prefix(shelly: bool) -> Vec<String> {
    let words: &[&str] = if shelly {
        &["shelly", "install", "standard"]
    } else if nix::unistd::geteuid().is_root() {
        &["pacman", "-S"]
    } else if host::installed("sudo") {
        &["sudo", "pacman", "-S"]
    } else {
        &[]
    };
    words.iter().map(|s| (*s).to_owned()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn removals_are_exact() {
        let pac = inventory::packages("pacman", "kate 24.12-1\n");
        let flat = inventory::packages(
            "flatpak",
            "org.kde.kate\tKate\t24\tuser\torg.kde.kate/x86_64/stable\tflathub\n",
        );
        assert_eq!(
            removal(&flat[0], false, false),
            "Remove via run_in_terminal: flatpak uninstall --user app/org.kde.kate/x86_64/stable"
        );
        assert_eq!(
            removal(&flat[0], true, true),
            "Shelly cannot select this exact installation or ref. Confirm a scoped Flatpak removal separately."
        );
        assert!(removal(&pac[0], false, true).starts_with("Multiple installed versions"));
        assert_eq!(
            removal(&pac[0], true, false),
            "Remove via run_in_terminal: shelly remove standard kate"
        );
        assert_eq!(
            shell_join(&["a b".into(), "it's".into(), "ok-1".into()]),
            "'a b' 'it'\"'\"'s' ok-1"
        );
    }
}
