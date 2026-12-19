//! The forms of git that only read, for `shell_reads`.
//!
//! Port of Happy Bot KDE `shell_read_git.py`, same lists. [`git_reads`] is
//! git's rule in `shell_read_forms::RULES`. In front of the subcommand only
//! options that choose the repository or the use of the pager are accepted, and
//! `-c name=value` only for a few settings that shape output: any other setting
//! can name a program for git to start (a pager, an external diff, an alias).
//! The subcommand must be one that looks: `status`, `log`, `show`, `diff`,
//! `blame`, `grep`, `shortlog`, `rev-list`, `cat-file` and the listing forms of
//! `branch`, `tag`, `remote`, `stash`, `reflog` and `config`, each with the
//! options its description names (`WALK` for walking commits, `DIFF` for shaping
//! a diff, taken from git's own usage text), or one of `ALWAYS`, which have no
//! option that writes or starts a program.
//!
//! Left out on purpose: `--output` (git creates the file as soon as it reads the
//! option), `--ext-diff` and `--textconv` (run the programs the repository's
//! configuration names), `--show-signature` (starts gpg), `-O` of grep (opens a
//! pager), `remote show` without `-n` (asks the remote, through whatever
//! program its address names), and every form that creates, renames or
//! deletes. Most long options are accepted only with their value attached
//! ("--format=%h"); those known to take the next word are listed so. git still
//! starts what the user's or the repository's own configuration names; this
//! module does not read configuration. Pure functions, no I/O.

use super::shell_read_options::{Options, Rule, Word, leading, merged, only, parse, spec};
use regex::Regex;
use std::{collections::HashMap, sync::LazyLock};

/// Options git takes in front of the subcommand. "-c name=value" is looked at in `git_reads`.
static GLOBAL: LazyLock<Options> = LazyLock::new(|| {
    spec(
        "pP C: c: --paginate --no-pager --no-optional-locks --literal-pathspecs --glob-pathspecs
        --noglob-pathspecs --icase-pathspecs --no-replace-objects --bare --version --git-dir==
        --work-tree== --namespace==",
    )
});
static SAFE_SETTING: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)\A(?:color\.[\p{L}\p{N}_.]+|core\.quotepath|core\.abbrev|advice\.[\p{L}\p{N}_]+)=[\p{L}\p{N}_.-]*\z")
        .expect("setting")
});
/// Options of the commit walk (log, show, reflog, shortlog, rev-list, stash list). "#" is "-5".
static WALK: LazyLock<Options> = LazyLock::new(|| {
    spec(
        "giFEPrtmc # n: --all --branches? --tags? --remotes? --not --stdin --no-walk? --do-walk
        --reflog --walk-reflogs --merge --boundary --all-match --invert-grep --regexp-ignore-case
        --basic-regexp --extended-regexp --fixed-strings --perl-regexp --remove-empty --merges
        --no-merges --no-min-parents --no-max-parents --first-parent --exclude-first-parent-only
        --full-history --dense --sparse --simplify-merges --simplify-by-decoration --ancestry-path?
        --show-pulls --bisect --cherry-mark --cherry-pick --left-only --right-only --cherry
        --date-order --author-date-order --topo-order --reverse --parents --children --left-right
        --graph --show-linear-break? --oneline --pretty? --abbrev-commit --no-abbrev-commit
        --expand-tabs? --no-expand-tabs --notes? --no-notes --relative-date --source --no-source
        --log-size --count --header --timestamp --objects --unpacked --[no-]decorate?
        --clear-decorations --[no-]mailmap --[no-]use-mailmap --full-diff --no-diff-merges
        --combined-all-paths --remerge-diff --cc --dd --[no-]quiet --since= --after= --until=
        --before= --author= --committer= --grep= --max-count= --skip= --date= --format== --glob==
        --exclude== --grep-reflog== --encoding== --min-parents== --max-parents== --diff-merges==
        --[no-]decorate-refs== --[no-]decorate-refs-exclude==",
    )
});
/// Options that shape a diff (diff, show, log -p, stash show).
static DIFF: LazyLock<Options> = LazyLock::new(|| {
    spec(
        "pusWzDwbaRq U? X? B? M? C? l? S: G: O: I: --patch --no-patch --[no-]function-context --raw
        --patch-with-raw --patch-with-stat --numstat --shortstat --cumulative --check --summary
        --name-only --name-status --[no-]compact-summary --binary --[no-]full-index --no-prefix
        --default-prefix --irreversible-delete --[no-]find-copies-harder --no-renames
        --[no-]rename-empty --[no-]follow --minimal --ignore-all-space --ignore-space-change
        --ignore-space-at-eol --ignore-cr-at-eol --ignore-blank-lines --[no-]indent-heuristic
        --patience --histogram --[no-]text --[no-]exit-code --[no-]quiet --no-ext-diff --no-textconv
        --ita-invisible-in-index --ita-visible-in-index --pickaxe-all --pickaxe-regex --cached
        --staged --merge-base --no-index --unified? --dirstat? --dirstat-by-file? --stat?
        --[no-]color? --[no-]abbrev? --break-rewrites? --find-renames? --find-copies? --word-diff?
        --color-words? --[no-]color-moved? --[no-]relative? --ignore-submodules? --submodule?
        --stat-width== --stat-name-width== --stat-graph-width== --stat-count==
        --ws-error-highlight== --src-prefix== --dst-prefix== --line-prefix== --inter-hunk-context==
        --output-indicator-new== --output-indicator-old== --output-indicator-context==
        --ignore-matching-lines== --diff-algorithm== --anchored== --word-diff-regex==
        --[no-]color-moved-ws== --rotate-to== --skip-to== --find-object== --diff-filter==
        --max-depth==",
    )
});
/// -L (a line range) belongs to log and show, not to rev-list.
static LOG: LazyLock<Options> = LazyLock::new(|| merged(&[&DIFF, &WALK, &spec("L:")]));
/// What "git branch" and "git tag" take when they list. --contains and its like
/// take the next word if there is one.
const LISTING: &str = "li --list --[no-]ignore-case --[no-]omit-empty --[no-]color? --[no-]column?
    --sort= --format= --points-at= --contains+ --no-contains+ --merged+ --no-merged+ ";
static BRANCHES: LazyLock<Options> = LazyLock::new(|| {
    spec(&format!(
        "{LISTING} avqr --all --remotes --[no-]verbose --[no-]quiet --[no-]show-current --[no-]abbrev?"
    ))
});
static TAGS: LazyLock<Options> = LazyLock::new(|| spec(&format!("{LISTING} n?")));
static CONFIG: LazyLock<Options> = LazyLock::new(|| {
    spec(
        "lz f: --list --get --get-all --get-regexp --all --regexp --fixed-value --global --local
        --system --worktree --name-only --show-names --show-origin --show-scope --null
        --[no-]includes --bool --int --bool-or-int --path --expiry-date --file== --type== --default==
        --value== --url==",
    )
});
static FORMS: LazyLock<HashMap<&'static str, Rule>> = LazyLock::new(|| {
    let status =
        "sbvz u? M? --[no-]short --[no-]branch --[no-]long --[no-]verbose --[no-]show-stash
        --[no-]ahead-behind --[no-]renames --[no-]null --[no-]porcelain? --[no-]ignored?
        --[no-]untracked-files? --[no-]ignore-submodules? --[no-]column? --find-renames?";
    // In shortlog -n, -s, -e and -c are its own flags; in a walk -n takes a number.
    let shortlog = "nsec w? --[no-]numbered --[no-]summary --[no-]email --[no-]committer --group==";
    let blame = "bcefnlpstw L: S: C? M? --[no-]incremental --[no-]root --[no-]show-stats
        --[no-]progress --[no-]score-debug --[no-]show-name --[no-]show-number --[no-]porcelain
        --[no-]line-porcelain --[no-]show-email --[no-]color-lines --[no-]color-by-age --minimal
        --reverse --first-parent --[no-]abbrev? --diff-algorithm== --[no-]ignore-rev==
        --[no-]ignore-revs-file== --[no-]contents== --since== --encoding== --date==";
    let grep = "aIiwvhHEGPFnlLoczpWqr # A: B: C: e: f: m: --[no-]cached --no-index --index
        --[no-]untracked --[no-]exclude-standard --[no-]recurse-submodules --[no-]invert-match
        --[no-]ignore-case --[no-]word-regexp --[no-]text --no-textconv --[no-]recursive
        --[no-]extended-regexp --[no-]basic-regexp --[no-]perl-regexp --[no-]fixed-strings
        --[no-]line-number --[no-]column --[no-]full-name --[no-]files-with-matches --[no-]name-only
        --[no-]files-without-match --[no-]null --[no-]only-matching --[no-]count --[no-]break
        --[no-]heading --[no-]show-function --[no-]function-context --[no-]quiet --[no-]all-match
        --and --or --not --[no-]color? --max-depth== --[no-]context== --before-context==
        --after-context== --[no-]threads== --[no-]max-count==";
    let cat_file = "eptsZ --[no-]use-mailmap --[no-]mailmap --[no-]buffer --[no-]follow-symlinks
        --[no-]unordered --batch-all-objects --batch? --batch-check? --batch-command?";
    HashMap::from([
        ("status", only(spec(status), None, &[])),
        ("log", only(LOG.clone(), None, &[])),
        ("show", only(LOG.clone(), None, &[])),
        ("diff", only(DIFF.clone(), None, &[])),
        ("rev-list", only(WALK.clone(), None, &[])),
        (
            "shortlog",
            only(merged(&[&WALK, &spec(shortlog)]), None, &[]),
        ),
        ("blame", only(spec(blame), None, &[])),
        ("grep", only(spec(grep), None, &[])),
        ("cat-file", only(spec(cat_file), None, &[])),
    ])
});
static STASH_SHOW: LazyLock<Rule> = LazyLock::new(|| {
    let untracked = spec("u --[no-]include-untracked --only-untracked");
    only(merged(&[&DIFF, &untracked]), None, &[])
});
/// Subcommands with no option that writes or starts a program: any arguments read.
const ALWAYS: &[&str] = &[
    "rev-parse",
    "ls-files",
    "ls-tree",
    "describe",
    "merge-base",
    "name-rev",
    "show-ref",
    "for-each-ref",
    "count-objects",
    "check-ignore",
    "version",
];

/// git branch and git tag only list: with a name and no --list they create one.
fn lists(arguments: &[Word], options: &Options) -> bool {
    parse(arguments, options).is_some_and(|(seen, found)| {
        found.is_empty() || ["-l", "--list"].iter().any(|name| seen.contains_key(*name))
    })
}

/// git config asking for settings. A name with a value sets it, and "edit" starts an editor.
fn config(arguments: &[Word]) -> bool {
    let Some((options, operands)) = parse(arguments, &CONFIG) else {
        return false;
    };
    if operands.iter().any(|w| w.several) {
        return false;
    }
    if let Some(first) = operands.first() {
        if first.is(&["get", "list"]) && first.fixed() {
            return operands.len() <= 2;
        }
        if !first.fixed() || first.is(&["set", "unset", "edit", "rename-section", "remove-section"])
        {
            return false;
        }
    }
    let asks = ["--get", "--get-all", "--get-regexp", "-l", "--list"]
        .iter()
        .any(|name| options.contains_key(*name));
    if asks {
        operands.len() <= 2
    } else {
        operands.len() == 1
    }
}

/// Whether the words after "git" make a command that only reads (see the header).
pub(super) fn git_reads(arguments: &[Word]) -> bool {
    let Some((options, rest)) = leading(arguments, &GLOBAL) else {
        return false;
    };
    // -c can name a program to run: a pager, an external diff, an alias.
    if !options
        .get("-c")
        .into_iter()
        .flatten()
        .all(|setting| SAFE_SETTING.is_match(setting))
    {
        return false;
    }
    let Some((command, rest)) = rest.split_first() else {
        return true;
    };
    if !command.fixed() {
        return false;
    }
    if command.is(ALWAYS) {
        return true;
    }
    if let Some(rule) = FORMS.get(&command[..]) {
        return rule(rest);
    }
    // The word after the subcommand can be read.
    let known = rest.first().filter(|w| w.fixed());
    let is = |names: &[&str]| known.is_some_and(|w| w.is(names));
    match &command[..] {
        "branch" => lists(rest, &BRANCHES),
        "tag" => lists(rest, &TAGS),
        "config" => config(rest),
        "reflog" if is(&["expire", "delete", "drop"]) => false,
        "reflog" if is(&["list", "exists"]) => only(Options::new(), None, &[])(&rest[1..]),
        "reflog" => only(LOG.clone(), None, &[])(if is(&["show"]) { &rest[1..] } else { rest }),
        "stash" if is(&["list"]) => only(LOG.clone(), None, &[])(&rest[1..]),
        "stash" if known.is_some() => is(&["show"]) && STASH_SHOW(&rest[1..]),
        "remote" if is(&["show"]) => only(spec("n"), None, &["-n"])(&rest[1..]),
        "remote" if is(&["get-url"]) => only(spec("--push --all"), None, &[])(&rest[1..]),
        "remote" => only(spec("v --verbose"), Some(0), &[])(rest),
        _ => false,
    }
}
