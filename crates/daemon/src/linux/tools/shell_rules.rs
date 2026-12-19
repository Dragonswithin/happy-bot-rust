//! Program-specific danger rules for the shell risk classifier.
//!
//! The tables and per-program judgements of Happy Bot KDE `shell_risk.py`:
//! programs that delete or make OS-level changes, privilege programs, wrappers,
//! package removers and installers (pacman, yay, paru, apt, dnf, zypper, snap,
//! flatpak; `--user` Flatpak installs excepted), Shelly, Git verbs that discard
//! or rewrite history, desktop-shell processes that must only be restarted
//! through their user service, moving or renaming several files at once, and
//! `>` redirections that overwrite an existing file or write to a system path.
//! Each function returns the approval reason, or `None` for an ordinary use.
//! Pure functions over already split words.
use super::{
    shell_risk::re,
    shell_words::{apart, base, split_commands, ungrouped, words},
};
use regex::Regex;
use std::{path::Path, sync::LazyLock};

pub(super) const DELETING: &[(&str, &str)] = &[
    ("rm", "deletes files"),
    ("rmdir", "deletes folders"),
    ("unlink", "deletes a file"),
    ("shred", "destroys file contents"),
    ("truncate", "empties or cuts a file"),
    ("wipe", "destroys file contents"),
    ("trash", "moves files to the trash"),
    ("trash-put", "moves files to the trash"),
    ("srm", "deletes files"),
];
pub(super) const SYSTEM: &[(&str, &str)] = &[
    ("dd", "writes raw data to a device or file"),
    ("wipefs", "erases filesystem signatures"),
    ("fdisk", "edits partitions"),
    ("sfdisk", "edits partitions"),
    ("cfdisk", "edits partitions"),
    ("parted", "edits partitions"),
    ("sgdisk", "edits partitions"),
    ("gdisk", "edits partitions"),
    ("blkdiscard", "discards a block device"),
    ("mkswap", "formats swap"),
    ("swapoff", "changes swap"),
    ("cryptsetup", "changes disk encryption"),
    ("lvremove", "removes a logical volume"),
    ("vgremove", "removes a volume group"),
    ("pvremove", "removes a physical volume"),
    ("grub-install", "changes the bootloader"),
    ("grub-mkconfig", "changes the bootloader"),
    ("bootctl", "changes the bootloader"),
    ("efibootmgr", "changes boot entries"),
    ("mkinitcpio", "rebuilds the boot image"),
    ("dracut", "rebuilds the boot image"),
    ("update-grub", "changes the bootloader"),
    ("update-initramfs", "rebuilds the boot image"),
    ("shutdown", "shuts the computer down"),
    ("poweroff", "shuts the computer down"),
    ("reboot", "restarts the computer"),
    ("halt", "halts the computer"),
    ("init", "changes the system run state"),
    ("telinit", "changes the system run state"),
    ("modprobe", "loads or removes a kernel module"),
    ("rmmod", "removes a kernel module"),
    ("insmod", "loads a kernel module"),
    ("chroot", "enters another system root"),
    ("umount", "unmounts a filesystem"),
    ("userdel", "deletes a user"),
    ("groupdel", "deletes a group"),
    ("passwd", "changes a password"),
    ("visudo", "edits sudo rules"),
];
pub(super) const DESKTOP: &[&str] = &["plasmashell", "kwin_wayland", "kwin_x11", "ksmserver"];
pub(super) const SHELL_RESTART: &str = "systemctl --user restart plasma-plasmashell.service";
pub(super) const PRIVILEGE: &[&str] = &["sudo", "pkexec", "doas", "su", "run0", "kdesu", "kdesudo"];
pub(super) const WRAPPERS: &[&str] = &[
    "env", "nice", "ionice", "nohup", "time", "command", "exec", "stdbuf", "setsid", "chrt",
    "builtin",
];
pub(super) const SHELLS: &[&str] = &["sh", "bash", "zsh", "dash", "fish", "ksh"];
pub(super) const INTERPRETERS: &[(&str, &str)] = &[
    ("python", "-c"),
    ("python3", "-c"),
    ("perl", "-e"),
    ("ruby", "-e"),
    ("node", "-e"),
    ("php", "-r"),
    ("lua", "-e"),
];
pub(super) const REMOVERS: &[(&str, &[&str])] = &[
    (
        "pacman",
        &["-R", "-Rs", "-Rns", "-Rn", "-Rsc", "-Rdd", "--remove"],
    ),
    ("yay", &["-R", "-Rs", "-Rns", "--remove"]),
    ("paru", &["-R", "-Rs", "-Rns", "--remove"]),
    ("apt", &["remove", "purge", "autoremove"]),
    ("apt-get", &["remove", "purge", "autoremove"]),
    ("dnf", &["remove", "erase", "autoremove"]),
    ("dnf5", &["remove", "erase", "autoremove"]),
    ("zypper", &["remove", "rm"]),
    ("flatpak", &["uninstall", "remove"]),
    ("snap", &["remove"]),
    ("pip", &["uninstall"]),
    ("pip3", &["uninstall"]),
    ("npm", &["uninstall", "rm", "remove"]),
    ("cargo", &["uninstall"]),
    ("pipx", &["uninstall"]),
];
pub(super) const RENAMING: &[&str] = &[
    "rename",
    "perl-rename",
    "file-rename",
    "prename",
    "mmv",
    "vidir",
    "qmv",
];
pub(super) const PASSWORD: &[&str] = &["sudo", "su", "doas", "run0", "passwd", "kdesu", "kdesudo"];
pub(super) static PAC_U: LazyLock<Regex> = LazyLock::new(|| re(r"^-[A-Za-z]*U"));
pub(super) static PAC_S: LazyLock<Regex> = LazyLock::new(|| re(r"^-[A-Za-z]*S"));
pub(super) static PAC_R: LazyLock<Regex> = LazyLock::new(|| re(r"^-[A-Za-z]*R"));
pub(super) fn lookup<'a>(table: &'a [(&str, &str)], name: &str) -> Option<&'a str> {
    table.iter().find(|(n, _)| *n == name).map(|(_, r)| *r)
}
pub(super) fn options_off(args: &[String]) -> Vec<&str> {
    args.iter()
        .map(String::as_str)
        .filter(|a| !a.starts_with('-'))
        .collect()
}
pub(super) fn first_program(words: &[&str]) -> String {
    words
        .iter()
        .find(|w| !w.starts_with('-'))
        .map(|w| base(w).to_owned())
        .unwrap_or_default()
}
pub(super) fn moves_several(program: &str, args: &[String], repeated: bool) -> Option<String> {
    if RENAMING.contains(&program) {
        return Some(format!("renames several files at once ({program})"));
    }
    if program != "mv" {
        return None;
    }
    if repeated {
        return Some("moves or renames files in a loop".into());
    }
    let (mut operands, mut done, mut target, mut skip) = (vec![], false, false, false);
    for a in args {
        if skip {
            skip = false;
        } else if !done && a == "--" {
            done = true;
        } else if !done && a.starts_with('-') {
            skip = a == "-t" || a == "--target-directory";
            target = target || skip || a.starts_with("--target-directory=") || a.starts_with("-t");
        } else {
            operands.push(a.as_str());
        }
    }
    let sources = if target {
        &operands[..]
    } else {
        &operands[..operands.len().saturating_sub(1)]
    };
    let glob = |s: &str| s.contains(['*', '?', '[']);
    if sources.len() > 1 || sources.len() == 1 && !target && operands.len() > 1 && glob(sources[0])
    {
        let what = if sources.len() > 1 {
            "several files".into()
        } else {
            format!("every file matching {}", sources[0])
        };
        return Some(format!("moves or renames {what} at once"));
    }
    None
}
pub(super) fn touches_desktop(program: &str, args: &[String]) -> Option<String> {
    let names: Vec<&str> = options_off(args).into_iter().map(base).collect();
    let ends = format!(
        "ends the desktop shell, leaving no panels or desktop; to restart it: {SHELL_RESTART}"
    );
    if matches!(program, "kquitapp6" | "kquitapp5" | "kquitapp" | "killall")
        && names.iter().any(|n| DESKTOP.contains(n))
    {
        return Some(ends);
    }
    if matches!(program, "pkill" | "kill")
        && names
            .iter()
            .any(|n| n.len() >= 4 && DESKTOP.iter().any(|p| p.contains(n) || n.contains(p)))
    {
        return Some(ends);
    }
    let info = args
        .iter()
        .any(|a| matches!(a.as_str(), "--version" | "-v" | "--help" | "-h"));
    let starts = DESKTOP.contains(&program)
        || matches!(program, "kstart6" | "kstart5" | "kstart")
            && names.iter().any(|n| DESKTOP.contains(n));
    (!info && starts).then(|| format!("starts a second desktop shell outside Plasma's own service; to restart it: {SHELL_RESTART}"))
}
pub(super) fn installs(program: &str, args: &[String]) -> Option<String> {
    if matches!(program, "pacman" | "yay" | "paru") {
        for a in args {
            let rest: String = a.trim_start_matches('-').chars().skip(1).collect();
            if PAC_U.is_match(a)
                || PAC_S.is_match(a) && !rest.contains(['s', 'i', 'c', 'p', 'g', 'l'])
            {
                return Some(format!(
                    "installs or upgrades system software ({program} {a})"
                ));
            }
        }
        return (matches!(program, "yay" | "paru") && args.is_empty())
            .then(|| format!("upgrades all system software ({program})"));
    }
    let verbs: &[&str] = match program {
        "apt" => &[
            "install",
            "upgrade",
            "full-upgrade",
            "dist-upgrade",
            "reinstall",
        ],
        "apt-get" => &["install", "upgrade", "dist-upgrade", "reinstall"],
        "dnf" | "dnf5" => &["install", "upgrade", "update", "reinstall", "distro-sync"],
        "zypper" => &["install", "in", "update", "up", "dist-upgrade", "dup"],
        "snap" => &["install", "refresh"],
        "flatpak" => &["install", "update", "upgrade"],
        _ => return None,
    };
    let words = options_off(args);
    let verb = *words.first()?;
    if !verbs.contains(&verb) || program == "flatpak" && args.iter().any(|a| a == "--user") {
        return None;
    }
    Some(format!(
        "installs or upgrades system software ({program} {verb})"
    ))
}
pub(super) fn shelly(args: &[String]) -> Option<String> {
    const LOOKS: &[&str] = &["search", "list", "list-updates", "news", "resolve", "help"];
    const OTHERS: &[&str] = &[
        "install",
        "upgrade",
        "update",
        "downgrade",
        "remove",
        "purify",
        "mark",
        "keyring",
        "repo-db",
        "sync",
        "config",
        "utility",
        "backup",
        "run",
        "build",
    ];
    let words = options_off(args);
    let verb = *words.first()?;
    if LOOKS.contains(&verb) {
        return None;
    }
    if matches!(verb, "remove" | "purify") {
        return Some(format!("removes installed software (shelly {verb})"));
    }
    if verb == "install" && words.get(1) == Some(&"flatpak") && args.iter().any(|a| a == "--user") {
        return None;
    }
    if matches!(verb, "install" | "upgrade" | "update" | "downgrade") {
        return Some(format!(
            "installs or upgrades system software (shelly {verb})"
        ));
    }
    if matches!(verb, "mark" | "keyring" | "repo-db") {
        return Some(format!(
            "changes how system software is installed (shelly {verb})"
        ));
    }
    (!OTHERS.contains(&verb)).then(|| "searches and then installs system software (shelly)".into())
}
pub(super) fn git(args: &[String], plain: &[&str]) -> Option<String> {
    let has = |list: &[&str]| args.iter().any(|a| list.contains(&a.as_str()));
    let (verb, rest) = plain.split_first().map_or(("", &[][..]), |(v, r)| (*v, r));
    let reason = match verb {
        "clean" => "deletes untracked files (git clean)",
        "reset" if has(&["--hard"]) => "discards uncommitted changes (git reset --hard)",
        "checkout" | "restore" if has(&["--"]) || rest.contains(&".") || verb == "restore" => {
            if has(&["--staged"]) {
                return None;
            }
            "discards uncommitted changes"
        }
        "push"
            if has(&["--force", "-f", "--force-with-lease", "--delete", "-d"])
                || rest.iter().any(|w| w.starts_with([':', '+'])) =>
        {
            "rewrites or deletes remote history"
        }
        "branch" if has(&["-D", "-d", "--delete"]) => "deletes a branch",
        "stash" if matches!(rest.first(), Some(&("drop" | "clear"))) => "deletes stashed changes",
        "tag" if has(&["-d", "--delete"]) => "deletes a tag",
        "reflog" if matches!(rest.first(), Some(&("expire" | "delete"))) => {
            "deletes the record of earlier commits (git reflog)"
        }
        "gc" if args
            .iter()
            .any(|a| matches!(a.strip_prefix("--prune="), Some("now" | "all"))) =>
        {
            "deletes unreachable commits now (git gc --prune)"
        }
        _ => return None,
    };
    Some(reason.into())
}
pub(super) static REDIRECT: LazyLock<Regex> = LazyLock::new(|| re(r"^(\d*|&)>(\|?)(.*)$"));
pub(super) fn system_path(path: &str, cwd: &str) -> bool {
    let full = super::paths::absolute(cwd, path).unwrap_or_else(|_| Path::new(path).to_path_buf());
    super::paths::SYSTEM_PATHS
        .iter()
        .any(|root| full.starts_with(root))
}
pub(super) fn redirections(tokens: &[String], cwd: &str) -> Option<String> {
    for (i, token) in tokens.iter().enumerate() {
        let Some(m) = REDIRECT.captures(token) else {
            continue;
        };
        if token.starts_with(">>") || re_append(token) {
            continue;
        }
        let target = m.get(3).map_or("", |g| g.as_str());
        let target = if target.is_empty() {
            tokens.get(i + 1).map_or("", String::as_str)
        } else {
            target
        };
        if target.is_empty() || target.starts_with('&') || target == "/dev/null" {
            continue;
        }
        if system_path(target, cwd) {
            return Some(format!("writes to the system path {target}"));
        }
        let full = super::paths::absolute(cwd, target).unwrap_or_else(|_| target.into());
        if full.metadata().is_ok_and(|m| m.is_file() && m.len() > 0) {
            return Some(format!("overwrites the existing file {target}"));
        }
    }
    None
}
pub(super) fn re_append(token: &str) -> bool {
    let digits = token.trim_start_matches(|c: char| c.is_ascii_digit());
    digits.starts_with(">>")
}
pub(super) fn really_redirects(line: &str, cwd: &str) -> bool {
    apart(line, 0).iter().any(|text| {
        split_commands(text).iter().any(|command| {
            words(ungrouped(command)).is_none_or(|t| redirections(&t, cwd).is_some())
        })
    })
}
