//! The reading forms of the programs that report on the system, for
//! `shell_read_forms::RULES`.
//!
//! Port of Happy Bot KDE `shell_read_system.py`, same lists. Services and logs
//! (systemctl, journalctl, loginctl, hostnamectl, timedatectl, busctl), the
//! network (nmcli, ip), sound (pactl, wpctl) and packages (pacman, flatpak).
//! Each of these both shows and changes the system, and a command word says
//! which, so a rule here accepts the words that show and, around them, only the
//! options it names. [`system_rules`] maps each program to its rule.
//!
//! Three of them read their words in a way of their own, and their rule follows
//! it: nmcli and ip take a command by its first letters (`nmcli radio wifi o`
//! switches the radio on, `ip link s` sets), and pacman's letters say both what
//! to do and how. An option that reaches another machine (`-H`, `-M`) or names a
//! message-bus address (`busctl --address`, which can name a program to start)
//! is in no list. Not counted as a change: a service the message bus starts
//! when it is asked about, and the package lists flatpak refreshes before it
//! searches. Pure functions, no I/O.

use super::shell_read_options::{Options, Rule, Word, first, leading, parse, spec, value_at};
use regex::Regex;
use std::{collections::HashSet, sync::LazyLock};

static SYSTEMCTL: LazyLock<Options> = LazyLock::new(|| {
    spec(
        "ahlqr n: o: p: P: t: --user --system --global --all --full --quiet --reverse --recursive
        --no-pager --no-legend --plain --failed --value --after --before --with-dependencies
        --show-types --no-ask-password --no-warn --help --version --lines= --output= --property=
        --type= --state= --legend= --timestamp=",
    )
});
const SYSTEMCTL_READS: &[&str] = &[
    "status",
    "show",
    "cat",
    "is-active",
    "is-enabled",
    "is-failed",
    "is-system-running",
    "list-units",
    "list-unit-files",
    "list-timers",
    "list-sockets",
    "list-dependencies",
    "list-jobs",
    "get-default",
    "show-environment",
    "list-automounts",
    "list-paths",
];

/// systemctl asking about units; with no command it lists them. -H and -M reach another machine.
fn systemctl(arguments: &[Word]) -> bool {
    let Some((_, rest)) = leading(arguments, &SYSTEMCTL) else {
        return false;
    };
    rest.first().is_none_or(|command| {
        command.fixed() && command.is(SYSTEMCTL_READS) && parse(&rest[1..], &SYSTEMCTL).is_some()
    })
}

static JOURNAL: LazyLock<Options> = LazyLock::new(|| {
    spec(
        "aefhklmNqrxWI c: D: F: g: i: M: o: p: S: t: T: u: U: n? b? --all --catalog --dmesg --fields
        --follow --header --help --list-boots --list-catalog --list-invocations --list-namespaces
        --merge --no-full --full --no-hostname --no-pager --no-tail --pager-end --quiet --reverse
        --show-cursor --system --user --utc --version --disk-usage --dump-catalog --truncate-newline
        --verify --after-cursor= --boot? --case-sensitive? --cursor= --directory=
        --exclude-identifier= --facility= --field= --file= --grep= --identifier= --invocation=
        --lines? --machine= --namespace= --output= --output-fields= --priority= --root= --since=
        --until= --unit= --user-unit= --verify-key=",
    )
});
static JOURNAL_COUNT: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\A(?:[-+]?\d+|all|[0-9a-f]{32})\z").expect("count"));

/// journalctl reading entries. --vacuum-*, --rotate, --flush, --sync,
/// --relinquish-var, --setup-keys, --update-catalog and --cursor-file change
/// the journal or write a file.
fn journalctl(arguments: &[Word]) -> bool {
    // "-n 50" and "-b -1": journalctl takes the number after these as their value.
    let mut words = vec![];
    let mut previous = &Word::default();
    for word in arguments {
        let counted = previous.fixed()
            && previous.is(&["-n", "--lines", "-b", "--boot"])
            && word.fixed()
            && JOURNAL_COUNT.is_match(word);
        if !counted {
            words.push(word.clone());
        }
        previous = word;
    }
    parse(&words, &JOURNAL).is_some()
}

// nmcli: every command of each object, to tell a shortened word from the start of another command.
static NMCLI: LazyLock<Options> = LazyLock::new(|| {
    spec(
        "tpsvho m: c: f: g: e: w: --terse --pretty --show-secrets --version --help --overview
        --mode= --colors= --fields= --get-values= --escape= --wait=",
    )
});
const NMCLI_OBJECTS: &str = "general networking radio connection device agent monitor help";
const NMCLI_GENERAL: &str = "status hostname permissions logging reload help";
const NMCLI_CONNECTION: &str =
    "show up down add modify clone edit delete monitor reload load import export migrate help";
const NMCLI_DEVICE: &str = "status show set connect reapply modify disconnect delete monitor wifi lldp up down \
     checkpoint help";

/// Whether nmcli takes the word as one of `wanted`. It takes the first name on
/// its list that begins with the word; the order of that list is not relied on,
/// so the word may begin no name outside `wanted`.
fn short(word: &Word, wanted: &str, among: &str) -> bool {
    let names: Vec<&str> = wanted.split_whitespace().collect();
    word.fixed()
        && names.iter().any(|name| name.starts_with(&word[..]))
        && !among
            .split_whitespace()
            .any(|name| !names.contains(&name) && name.starts_with(&word[..]))
}

/// nmcli showing state: the status and show commands of each object, and its monitors.
fn nmcli(arguments: &[Word]) -> bool {
    let Some((_, rest)) = leading(arguments, &NMCLI) else {
        return false;
    };
    if rest.iter().any(|w| w.loose() || w.vanish) {
        return false;
    }
    let Some(thing) = rest.first() else {
        return true;
    };
    if short(thing, "monitor help", NMCLI_OBJECTS) {
        return true;
    }
    let command = rest.get(1);
    let more = rest.get(2..).unwrap_or_default();
    let is = |wanted: &str, among: &str| command.is_some_and(|c| short(c, wanted, among));
    if short(thing, "general", NMCLI_OBJECTS) {
        // With a word more, hostname and logging set it.
        return command.is_none()
            || is("status permissions help", NMCLI_GENERAL)
            || (is("hostname logging", NMCLI_GENERAL) && more.is_empty());
    }
    if short(thing, "networking", NMCLI_OBJECTS) {
        return command.is_none() || is("connectivity help", "on off connectivity help");
    }
    if short(thing, "radio", NMCLI_OBJECTS) {
        // A word after the kind of radio switches it, "o" for "on" included.
        return more.is_empty()
            && (command.is_none() || is("all wifi wwan help", "all wifi wwan help on off"));
    }
    if short(thing, "connection", NMCLI_OBJECTS) {
        return command.is_none() || is("show help", NMCLI_CONNECTION);
    }
    if short(thing, "device", NMCLI_OBJECTS) {
        if is("wifi", NMCLI_DEVICE) {
            return more.first().is_none_or(|word| {
                short(
                    word,
                    "list help",
                    "list connect hotspot rescan show-password help",
                )
            });
        }
        return command.is_none() || is("status show lldp monitor help", NMCLI_DEVICE);
    }
    false
}

const IP_FLAGS: &[&str] = &[
    "-4",
    "-6",
    "-0",
    "-B",
    "-M",
    "-s",
    "-stats",
    "-statistics",
    "-d",
    "-details",
    "-h",
    "-human",
    "-human-readable",
    "-j",
    "-json",
    "-p",
    "-pretty",
    "-o",
    "-oneline",
    "-r",
    "-resolve",
    "-t",
    "-timestamp",
    "-ts",
    "-tshort",
    "-br",
    "-brief",
    "-c",
    "-color",
    "-a",
    "-all",
    "-iec",
    "-N",
    "-Numeric",
    "-V",
    "-Version",
];
const IP_SHOWS: &[&str] = &[
    "", "show", "sho", "sh", "list", "lis", "li", "lst", "ls", "get", "help",
];
static IP_COLOR: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\A-c(?:olor)?=[\p{L}\p{N}_]+\z").expect("ip"));

/// ip showing addresses, links, routes and the like. -batch runs commands from
/// a file. ip takes a command by its first letters and the first match on its
/// list: "s" is "show" for some objects and "set" for others.
fn ip(arguments: &[Word]) -> bool {
    let mut words = arguments;
    while let Some(word) = words.first().filter(|w| w.starts_with('-')) {
        if !word.fixed() {
            return false;
        }
        // ip reads "--brief" as "-brief".
        let name = if word.starts_with("--") {
            &word[1..]
        } else {
            &word[..]
        };
        if [
            "-f", "-family", "-n", "-netns", "-l", "-loops", "-rc", "-rcvbuf",
        ]
        .contains(&name)
        {
            if !value_at(words, 1) {
                return false;
            }
            words = &words[2..];
        } else if IP_FLAGS.contains(&name) || IP_COLOR.is_match(name) {
            words = &words[1..];
        } else {
            return false;
        }
    }
    if words.iter().any(Word::loose) || !words.iter().take(2).all(Word::fixed) {
        return false;
    }
    let thing = words.first().map_or("", |w| &w[..]);
    let command = words.get(1).map_or("", |w| &w[..]);
    if thing.chars().count() > 1 && "monitor".starts_with(thing) {
        return true;
    }
    if command == "s" {
        return !thing.is_empty()
            && ["address", "route", "rule", "neighbor", "neighbour"]
                .iter()
                .any(|name| name.starts_with(thing));
    }
    IP_SHOWS.contains(&command)
}

fn pacman_operation(name: &str) -> Option<char> {
    Some(match name {
        "--database" => 'D',
        "--files" => 'F',
        "--query" => 'Q',
        "--remove" => 'R',
        "--sync" => 'S',
        "--deptest" => 'T',
        "--upgrade" => 'U',
        "--version" => 'V',
        _ => return None,
    })
}

/// pacman's operations that only look -> the letters and the long options each may have.
fn pacman_allowed(operation: char) -> Option<(&'static str, &'static str)> {
    Some(match operation {
        'Q' => (
            "bcdegiklmnopqrstuv",
            "--changelog --deps --explicit --groups --info --check --list --foreign --native --owns \
             --file --quiet --search --unrequired --upgrades --verbose --color --dbonly --dbpath --root",
        ),
        'S' => (
            "silgpq",
            "--search --info --list --groups --print --print-format --quiet --color",
        ),
        'F' => (
            "lxqv",
            "--list --regex --quiet --verbose --machinereadable --color",
        ),
        'T' => ("v", "--verbose --color"),
        'V' => ("", ""),
        _ => return None,
    })
}

/// pacman asking: the local database (-Q), the file database (-F) without a
/// refresh, a dependency test (-T), and the sync database (-S) only to search,
/// describe, list or print, never with -y, -u, -c or -w.
fn pacman(arguments: &[Word]) -> bool {
    let mut letters = String::new();
    let mut long: HashSet<&str> = HashSet::new();
    for word in arguments {
        if word.loose() || (word.starts_with('-') && !word.fixed()) {
            return false;
        }
        if word.starts_with("--") {
            long.insert(word.split_once('=').map_or(&word[..], |(name, _)| name));
        } else if word.starts_with('-') && *word != "-" {
            letters.push_str(&word[1..]);
        }
    }
    let operations: HashSet<char> = letters
        .chars()
        .filter(|c| c.is_uppercase())
        .chain(long.iter().filter_map(|name| pacman_operation(name)))
        .collect();
    long.retain(|name| pacman_operation(name).is_none());
    let mut operations = operations.into_iter();
    let (Some(operation), None) = (operations.next(), operations.next()) else {
        return false;
    };
    let Some((allowed, allowed_long)) = pacman_allowed(operation) else {
        return false;
    };
    let modifiers: HashSet<char> = letters.chars().filter(|c| !c.is_uppercase()).collect();
    let allowed_long: HashSet<&str> = allowed_long.split_whitespace().collect();
    if !modifiers.iter().all(|c| allowed.contains(*c)) || !long.is_subset(&allowed_long) {
        return false;
    }
    operation != 'S'
        || modifiers.iter().any(|c| "silgp".contains(*c))
        || ["--search", "--info", "--list", "--groups", "--print"]
            .iter()
            .any(|name| long.contains(name))
}

/// A rule: only the options of `text`, and operands that are exactly one of the `accepted` lists.
fn operands(text: &str, accepted: &'static [&'static [&'static str]]) -> Rule {
    let options = spec(text);
    Box::new(move |arguments| {
        parse(arguments, &options).is_some_and(|(_, found)| {
            found.iter().all(Word::fixed)
                && accepted.iter().any(|list| {
                    list.len() == found.len() && list.iter().zip(&found).all(|(a, b)| *b == *a)
                })
        })
    })
}

/// Options the systemd tools below share.
const SYSTEMD: &str = " h --help --version --no-pager --no-ask-password";
const FLATPAK: &str = "hudajrcosmMelv --help --user --system --show-details --runtime --app --all --json
    --show-ref --show-commit --show-origin --show-size --show-metadata --show-runtime --show-sdk
    --show-permissions --show-extensions --show-location --verbose --ostree-verbose --show-disabled
    --updates --cached --sideloaded --reverse --version --default-arch --supported-arches --gl-drivers
    --installations --installation= --arch= --app-runtime= --columns= --file-access= --since= --until=";

/// Each program of this module with its rule.
pub(super) fn system_rules() -> Vec<(&'static str, Rule)> {
    vec![
        ("ip", Box::new(ip)),
        ("journalctl", Box::new(journalctl)),
        ("nmcli", Box::new(nmcli)),
        ("pacman", Box::new(pacman)),
        ("systemctl", Box::new(systemctl)),
        // busctl call, set-property and emit act on a service; --address can name a program to start.
        (
            "busctl",
            first(
                "list status tree introspect get-property",
                &format!(
                    "lqj --system --user --full --verbose --unique --acquired --activatable
                    --show-machine --xml-interface --list --quiet --no-legend --json= --timeout=
                    --match= --size= {SYSTEMD}"
                ),
                true,
            ),
        ),
        (
            "flatpak",
            first(
                "list info search remotes remote-ls history ps",
                FLATPAK,
                true,
            ),
        ),
        // A name after hostname, icon-name, chassis, deployment or location sets it.
        (
            "hostnamectl",
            operands(
                &format!("j --static --transient --pretty --json= {SYSTEMD}"),
                &[
                    &[],
                    &["status"],
                    &["hostname"],
                    &["icon-name"],
                    &["chassis"],
                    &["deployment"],
                    &["location"],
                ],
            ),
        ),
        (
            "loginctl",
            first(
                "list-sessions session-status show-session list-users user-status show-user
                list-seats seat-status show-seat",
                &format!(
                    "alj n: o: p: P: --all --full --value --no-legend --lines= --output=
                    --property= --json= {SYSTEMD}"
                ),
                true,
            ),
        ),
        (
            "pactl",
            first(
                "stat info list get-default-sink get-default-source get-sink-volume
                get-source-volume get-sink-mute get-source-mute",
                "h f: s: n: --help --version --format= --server= --client-name=",
                false,
            ),
        ),
        (
            "timedatectl",
            operands(
                &format!("a p: P: --all --value --monitor --property= {SYSTEMD}"),
                &[
                    &[],
                    &["status"],
                    &["show"],
                    &["list-timezones"],
                    &["timesync-status"],
                    &["show-timesync"],
                ],
            ),
        ),
        (
            "wpctl",
            first(
                "status get-volume inspect list get-profile get-route",
                "hknra --help --nick --name --referenced --associated",
                false,
            ),
        ),
    ]
}
