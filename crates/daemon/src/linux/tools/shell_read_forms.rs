//! The reading forms of programs, for `shell_reads`: which programs only read,
//! and with which arguments.
//!
//! Port of Happy Bot KDE `shell_read_forms.py`, same tables. [`ALWAYS`] names
//! the programs none of whose options writes a file, changes a setting or starts
//! another program, so any arguments read. [`RULES`] gives every other
//! recognised program a rule that is handed the words after the program's name
//! and says whether this use only reads. A rule names the options it accepts
//! (`shell_read_options`), so an option it does not name, a new one included,
//! is not a read; the comment beside a rule says which options were left out and
//! what they do. The programs that report on the system are in
//! `shell_read_system`, sed and awk in `shell_read_scripts`, git in
//! `shell_read_git`, and the programs that read their options in a way of their
//! own (find, less, tar, tree, xxd) in `shell_read_walks`; their rules are part
//! of `RULES` all the same.
//!
//! A program in neither table is not a read: a shell, an interpreter, `sudo`,
//! `xargs`, `tee`. Not counted as a change: what a program keeps for itself
//! while it reads (a cache, a history of searches), and a well-known helper it
//! starts to open what it was asked to read (gzip for `tar -z`, `rg -z` and
//! `file -z`, `pr` for `diff -l`).

use super::shell_read_git::git_reads;
use super::shell_read_options::{Options, Rule, Word, only, parse, spec, value_at};
use super::shell_read_scripts::{awk_reads, sed_reads};
use super::shell_read_system::system_rules;
use super::shell_read_walks::{find, less, tar, tree, xxd};
use regex::Regex;
use std::{
    collections::{HashMap, HashSet},
    sync::LazyLock,
};

/// Programs that only read whatever their arguments.
pub(super) static ALWAYS: LazyLock<HashSet<&'static str>> = LazyLock::new(|| {
    "cat tac nl ls dir grep egrep fgrep head tail wc cut tr column fold rev strings od hexdump echo true
    false pwd cd id whoami groups uname uptime cal df du free ps pidof top seq sleep stat which whereis
    type realpath readlink basename dirname printenv locale getent lsblk lscpu lsusb lspci lsmod lsof
    findmnt diff cmp comm md5sum sha1sum sha256sum sha512sum b2sum cksum jq more kreadconfig5
    kreadconfig6 lsattr nproc arch glxinfo clinfo fc-list fc-match"
        .split_whitespace()
        .collect()
});

/// bash's test and [. -v and -R look a variable up and, for an array element,
/// work its index out as arithmetic, which runs a command substitution in it.
fn test(arguments: &[Word]) -> bool {
    !arguments.iter().any(|word| {
        word.loose() || word.is(&["-v", "-R"]) || (word.starts_with('-') && word.expands)
    })
}

/// The file and string tests of [[ ]]. Absent: -v and -R (as in test), the
/// number tests -eq, -ne, -lt, -le, -gt and -ge, which work both sides out as
/// arithmetic, and =~, which leaves its match in a variable.
const CONDITIONS: &[&str] = &[
    "-a", "-b", "-c", "-d", "-e", "-f", "-g", "-h", "-k", "-p", "-r", "-s", "-t", "-u", "-w", "-x",
    "-G", "-L", "-N", "-O", "-S", "-n", "-z", "-o", "-nt", "-ot", "-ef",
];

/// bash's [[ ... ]] with tests from CONDITIONS only, and whole: "&&", "||" and
/// brackets inside it end the command for the line's reader, and what follows
/// them would be read as a command of its own.
fn conditional(arguments: &[Word]) -> bool {
    let Some((last, rest)) = arguments.split_last() else {
        return false;
    };
    *last == "]]"
        && last.fixed()
        && !rest
            .iter()
            .any(|word| word.is(&["=~", "]]"]) || (word.starts_with('-') && !word.is(CONDITIONS)))
}

/// xclip printing a selection (-o). Without -o it replaces the selection with what it reads.
fn xclip(arguments: &[Word]) -> bool {
    let (mut prints, mut at) = (false, 0);
    while at < arguments.len() {
        let word = &arguments[at];
        at += 1;
        if !word.fixed() {
            return false;
        }
        if word.is(&["-selection", "-sel", "-t", "-target", "-d", "-display"]) {
            if !value_at(arguments, at) {
                return false;
            }
            at += 1;
        } else if word.is(&["-o", "-out"]) {
            prints = true;
        } else if !word.is(&[
            "-r",
            "-rmlastnl",
            "-quiet",
            "-silent",
            "-verbose",
            "-noutf8",
        ]) {
            return false;
        }
    }
    prints
}

/// qdbus listing services, the objects of a service or the members of an
/// object. A third word names a method to call. --bus (--address in Qt 5) takes
/// an address, which can name a program to start.
fn qdbus(arguments: &[Word]) -> bool {
    let mut at = 0;
    while at < arguments.len() && arguments[at].starts_with('-') {
        let word = &arguments[at];
        if !word.fixed() || !word.is(&["--system", "--session", "--literal", "--help"]) {
            return false;
        }
        at += 1;
    }
    arguments.len() - at <= 2 && !arguments[at..].iter().any(|w| w.loose() || w.several)
}

static BLKID: LazyLock<Options> = LazyLock::new(|| {
    spec(
        "dDhiklpV c: H: L: n: o: O: s: S: t: u: U: --help --info --list-filesystems --list-one
        --no-encoding --no-part-details --probe --version --hint= --label= --match-tag= --match-token=
        --match-types= --offset= --output= --size= --usages= --uuid= --cache-file=",
    )
});

/// blkid looking devices up. -g and a cache file other than /dev/null rewrite its cache.
fn blkid(arguments: &[Word]) -> bool {
    parse(arguments, &BLKID).is_some_and(|(seen, _)| {
        ["-c", "--cache-file"]
            .iter()
            .flat_map(|name| seen.get(*name).into_iter().flatten())
            .all(|value| *value == "/dev/null")
    })
}

static DATE: LazyLock<Options> = LazyLock::new(|| {
    spec(
        "uR I? d: r: f: --utc --universal --rfc-email --debug --resolution --help --version
        --iso-8601? --date= --reference= --file= --rfc-3339=",
    )
});

/// date printing the time. -s, or an operand that is not a "+FORMAT", sets the clock.
fn date(arguments: &[Word]) -> bool {
    parse(arguments, &DATE).is_some_and(|(_, found)| found.iter().all(|w| w.starts_with('+')))
}

/// "command -v NAME" says where a program is. Without -v or -V it runs NAME,
/// which `shell_reads` looks through.
fn command(arguments: &[Word]) -> bool {
    arguments.len() > 1
        && arguments[0].fixed()
        && arguments[0].is(&["-v", "-V"])
        && !arguments[1..]
            .iter()
            .any(|w| w.loose() || w.vanish || w.starts_with('-'))
}

/// pgrep shares pkill's options; --signal is said to send one.
fn pgrep(arguments: &[Word]) -> bool {
    !arguments.iter().any(|w| w.loose() || w.starts_with("--si"))
}

/// bash's printf -v sets a variable, PATH among them, for the commands after it on the line.
fn printf(arguments: &[Word]) -> bool {
    arguments.first().is_none_or(|first| {
        !first.loose()
            && !first.vanish
            && ((*first == "--" && first.fixed()) || !first.starts_with('-'))
    })
}

static UPPER: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\A[A-Z]+\z").expect("upper"));

/// Old versions of xdg-user-dir are a shell script that passes its argument to eval.
fn xdg_user_dir(arguments: &[Word]) -> bool {
    arguments.len() <= 1 && arguments.iter().all(|w| w.fixed() && UPPER.is_match(w))
}

fn rule(function: fn(&[Word]) -> bool) -> Rule {
    Box::new(function)
}

/// Programs that only read in the forms their rule accepts. A rule is given the words after the program.
pub(super) static RULES: LazyLock<HashMap<&'static str, Rule>> = LazyLock::new(|| {
    let mut rules: HashMap<&'static str, Rule> = system_rules().into_iter().collect();
    rules.extend([
        ("awk", rule(awk_reads)),
        ("gawk", rule(awk_reads)),
        ("blkid", rule(blkid)),
        ("date", rule(date)),
        ("find", rule(find)),
        ("git", rule(git_reads)),
        ("less", rule(less)),
        ("qdbus", rule(qdbus)),
        ("qdbus6", rule(qdbus)),
        ("sed", rule(sed_reads)),
        ("tar", rule(tar)),
        ("test", rule(test)),
        ("[", rule(test)),
        ("[[", rule(conditional)),
        ("tree", rule(tree)),
        ("xclip", rule(xclip)),
        ("xxd", rule(xxd)),
        ("command", rule(command)),
        ("pgrep", rule(pgrep)),
        ("printf", rule(printf)),
        ("xdg-user-dir", rule(xdg_user_dir)),
    ]);
    let described: [(&'static str, &str, Option<usize>, &'static [&'static str]); 13] = [
        // ag --pager starts a program. Its long options take a value only attached.
        (
            "ag",
            "isSwvlLcoQFnuUtaz0H A: B: C: G: g: m: --ignore-case --case-sensitive --smart-case
            --word-regexp --invert-match --files-with-matches --files-without-matches --count
            --only-matching --literal --fixed-strings --hidden --unrestricted --all-text --all-types
            --search-binary --search-zip --follow --nocolor --color --column --nogroup --group
            --noheading --heading --nobreak --break --numbers --nonumbers --stats --stats-only --vimgrep
            --null --print0 --silent --one-device --nopager --passthrough --filename --nofilename
            --list-file-types --version --help --print-long-lines --nomultiline --multiline --after==
            --before== --context== --file-search-regex== --filename-pattern== --max-count== --depth==
            --ignore== --ignore-dir== --path-to-ignore== --workers== --width==",
            None,
            &[],
        ),
        // dmesg -C, -c, -D, -E and -n clear the buffer or change what reaches the console.
        (
            "dmesg",
            "deHJkLpPrSTtuVwWxh l: f: F: K: s: --ctime --decode --follow --follow-new --force-prefix
            --help --human --json --kernel --noescape --nopager --notime --raw --reltime --show-delta
            --syslog --userspace --version --color? --buffer-size= --facility= --file= --kmsg-file=
            --level= --since= --time-format= --until=",
            None,
            &[],
        ),
        // "env" alone prints the environment; with arguments it runs a program.
        ("env", "", Some(0), &[]),
        // file -C compiles a magic file.
        (
            "file",
            "0bcdhikLlNnprsSvzZ e: f: F: m: P: --apple --brief --checking-printout --debug
            --dereference --no-dereference --extension --help --keep-going --list --mime
            --mime-encoding --mime-type --no-buffer --no-pad --no-sandbox --preserve-date --print0 --raw
            --special-files --uncompress --uncompress-noreport --version --exclude= --exclude-quiet=
            --files-from= --magic-file= --parameter= --separator=",
            None,
            &[],
        ),
        // hostname NAME, -F and -b set the name.
        (
            "hostname",
            "adfisyAIVh --alias --aliases --all-fqdns --all-ip-addresses --domain --fqdn --long
            --ip-address --ip-addresses --short --yp --nis --version --help --usage",
            Some(0),
            &[],
        ),
        // kscreen-doctor's operands (output.NAME.disable) and -d change the displays.
        ("kscreen-doctor", "ojh --outputs --json --help --help-all --version", Some(0), &[]),
        // rg --pre and --hostname-bin start a program.
        (
            "rg",
            "iSswxvnNlLcoqHIFPUuzabp0hV. e: f: g: G: t: T: m: A: B: C: d: j: M: r: E: --ignore-case
            --smart-case --case-sensitive --word-regexp --line-regexp --invert-match --line-number
            --no-line-number --files-with-matches --files-without-match --count --count-matches
            --only-matching --quiet --with-filename --no-filename --fixed-strings --pcre2 --multiline
            --multiline-dotall --hidden --no-ignore --no-ignore-vcs --no-ignore-parent
            --no-ignore-global --no-ignore-dot --follow --text --binary --search-zip --files --heading
            --no-heading --column --no-column --vimgrep --json --null --null-data --trim --pretty
            --stats --no-messages --no-config --unrestricted --crlf --debug --trace --type-list
            --version --help --byte-offset --no-unicode --passthru --sort-files --one-file-system
            --line-buffered --block-buffered --glob-case-insensitive --no-require-git --include-zero
            --max-columns-preview --stop-on-nonmatch --regexp= --file= --glob= --glob-not= --iglob=
            --type= --type-not= --type-add= --type-clear= --max-count= --after-context=
            --before-context= --context= --max-depth= --threads= --max-columns= --max-filesize=
            --replace= --encoding= --color= --colors= --sort= --sortr= --path-separator=
            --context-separator= --ignore-file= --engine= --generate=",
            None,
            &[],
        ),
        // sensors -s writes the limits its configuration sets.
        (
            "sensors",
            "Afhjnuv c: --allow-no-sensors --bus-list --fahrenheit --help --no-adapter --version
            --config-file=",
            None,
            &[],
        ),
        // sort -o writes a file and --compress-program starts a program.
        (
            "sort",
            "bdfghiMnRrVcCmsuz k: t: S: T: --ignore-leading-blanks --dictionary-order --ignore-case
            --general-numeric-sort --ignore-nonprinting --month-sort --human-numeric-sort
            --numeric-sort --random-sort --reverse --version-sort --check? --merge --stable --unique
            --zero-terminated --debug --help --version --key= --field-separator= --buffer-size=
            --temporary-directory= --parallel= --batch-size= --sort= --random-source= --files0-from=",
            None,
            &[],
        ),
        // uniq's second operand is the file it writes.
        (
            "uniq",
            "cdDiuz f: s: w: --count --repeated --unique --ignore-case --zero-terminated
            --all-repeated? --group? --skip-fields= --skip-chars= --check-chars= --help --version",
            Some(1),
            &[],
        ),
        // vulkaninfo --html, --json and -o write a file.
        (
            "vulkaninfo",
            "h --summary --text --show-all --show-formats --show-promoted-structs --show-tool-props
            --show-video-props --help",
            Some(0),
            &[],
        ),
        // wl-paste --watch starts a program at every change of the clipboard.
        (
            "wl-paste",
            "lpnvh t: s: --list-types --primary --no-newline --version --help --type= --seat=",
            Some(0),
            &[],
        ),
        // xsel prints a selection only when told to; otherwise it may replace it with what it reads.
        (
            "xsel",
            "obps --output --clipboard --primary --secondary --help --version",
            Some(0),
            &["-o", "--output"],
        ),
    ];
    rules.extend(
        described
            .into_iter()
            .map(|(name, text, operands, needs)| (name, only(spec(text), operands, needs))),
    );
    // yq -i edits the file in place and -s writes one file for each result. Two programs have
    // this name, so no option is taken to use the next word.
    let yq = "rnecjMCPNyYvV I? o? p? --raw-output --null-input --exit-status --compact-output
        --tojson --no-colors --colors --prettyPrint --no-doc --yaml-output --verbose --version --help
        --indent== --output-format== --input-format==";
    rules.insert("yq", only(spec(yq), None, &[]));
    rules
});
