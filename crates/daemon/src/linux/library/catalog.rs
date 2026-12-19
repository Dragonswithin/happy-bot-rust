//! What the offline library offers: the archives setup lists, what each one
//! is, and which suit this computer. Port of the reference `offline_catalog.py`.
//!
//! The offers, their groups and the edition names live in `offers.json` (a
//! data copy of the reference `OFFERS`, `GROUPS` and `FLAVOURS`, in the same
//! order). An offer's `book` has `{lang}` where Kiwix makes it per language and
//! `{flavour}` where it makes several editions (`mini`, `nopic`, `maxi`), the
//! preferred edition first. Sizes and builds are never kept here; setup reads
//! them from Kiwix's listings (`kiwix.rs`).
//!
//! `recommendation` says why an offer suits this computer: `always`; a
//! distribution listed in `distros` matching `ID` or `ID_LIKE` in
//! `/etc/os-release`; or, on a programmer's computer (Git installed), a tool
//! listed in `programs` found on `PATH`. `matched` goes the other way, from a
//! book on disk to its offer, for titles (`describe`), the Kiwix folder to
//! update from (`directory_for`) and the titles search leaves out
//! (`skip_titles`: the ArchWiki's translations). Nothing here touches the
//! network; `system` reads one file and searches `PATH`.
use happy_bot_platform::files;
use regex::Regex;
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
    sync::LazyLock,
};

const LANG: &str = r"[a-z]{2,3}(?:-[a-z]+)?";
const DEVELOPER_TOOLS: &[&str] = &["git"];
/// The ArchWiki archive carries every translation beside the English page
/// ("Pacman (Русский)").
const TRANSLATED: &str = r"\((?:Español|Français|Italiano|Deutsch|Português|Polski|Magyar|Türkçe|Čeština|Suomi|Svenska|Nederlands|Dansk|Română|Hrvatski|Català|Bosanski|Lietuvių|Slovenčina|Bahasa Indonesia|Tiếng Việt|Norsk Bokmål|[^\x00-\x7f][^()]*)\)";

/// One archive setup lists.
#[derive(Deserialize)]
pub(super) struct Offer {
    pub id: String,
    pub title: String,
    pub description: String,
    pub group: String,
    /// Kiwix's folder for it.
    pub directory: String,
    book: String,
    #[serde(default)]
    flavours: Vec<String>,
    #[serde(default)]
    always: bool,
    #[serde(default)]
    distros: Vec<String>,
    #[serde(default)]
    programs: Vec<String>,
    /// Why it is recommended; `{os}` is the system's name.
    #[serde(default)]
    reason: String,
    #[serde(default)]
    skip_translations: bool,
}
impl Offer {
    fn by_language(&self) -> bool {
        self.book.contains("{lang}")
    }
    /// The titles search leaves out for this offer, if any.
    pub fn skip_titles(&self) -> Option<&'static Regex> {
        static SKIP: LazyLock<Regex> = LazyLock::new(|| Regex::new(TRANSLATED).unwrap());
        self.skip_translations.then(|| &*SKIP)
    }
}
#[derive(Deserialize)]
struct Data {
    groups: Vec<(String, String)>,
    flavours: BTreeMap<String, (String, String)>,
    offers: Vec<Offer>,
}
static DATA: LazyLock<Data> =
    LazyLock::new(|| serde_json::from_str(include_str!("offers.json")).expect("valid offers"));
static PATTERNS: LazyLock<Vec<Regex>> = LazyLock::new(|| DATA.offers.iter().map(pattern).collect());

fn pattern(offer: &Offer) -> Regex {
    let escaped = regex::escape(&offer.book)
        .replace(r"\{lang\}", &format!("(?P<lang>{LANG})"))
        .replace(r"\{flavour\}", "(?P<flavour>maxi|nopic|mini)");
    Regex::new(&format!("^(?:{escaped})$")).unwrap()
}

pub(super) fn offers() -> &'static [Offer] {
    &DATA.offers
}
/// `[{id, title}]` of the groups, in the order setup shows them.
pub(super) fn groups() -> Value {
    DATA.groups
        .iter()
        .map(|(id, title)| json!({"id":id,"title":title}))
        .collect()
}
/// `(label, detail)` of one edition, or empty texts for an unknown one.
pub(super) fn flavour(name: &str) -> (&'static str, &'static str) {
    DATA.flavours.get(name).map_or(("", ""), |(label, detail)| {
        (label.as_str(), detail.as_str())
    })
}

/// `(offer, language, flavour)` for a book's name, or `None` when Happy Bot
/// does not list it.
pub(super) fn matched(book: &str) -> Option<(&'static Offer, String, String)> {
    DATA.offers
        .iter()
        .zip(PATTERNS.iter())
        .find_map(|(offer, p)| {
            let found = p.captures(book)?;
            let lang = found.name("lang").map(|m| m.as_str().to_owned());
            let lang = lang.unwrap_or_else(|| if offer.by_language() { "" } else { "en" }.into());
            let flavour = found.name("flavour").map_or("", |m| m.as_str()).to_owned();
            Some((offer, lang, flavour))
        })
}
/// Kiwix's folder for `book`, or "" when Happy Bot does not list it.
pub(super) fn directory_for(book: &str) -> &'static str {
    matched(book).map_or("", |(offer, ..)| offer.directory.as_str())
}
/// `{title, edition, language, offer}` to show for a book on disk; an unlisted
/// book shows its own name.
pub(super) fn describe(book: &str) -> Value {
    match matched(book) {
        None => json!({"title":book.replace('_'," "),"edition":"","language":"","offer":""}),
        Some((offer, language, edition)) => json!({"title":offer.title,
            "edition":flavour(&edition).0,"language":language,"offer":offer.id}),
    }
}
pub(super) fn title(book: &str) -> String {
    describe(book)["title"].as_str().unwrap_or(book).to_owned()
}

/// `(language, [(flavour, book)])` Kiwix publishes for `offer`, preferred
/// edition first: in `language` where it exists, else in English.
pub(super) fn editions<T>(
    offer: &Offer,
    language: &str,
    published: &BTreeMap<String, T>,
) -> (String, Vec<(String, String)>) {
    let languages: Vec<&str> = if offer.by_language() {
        let mut l = vec![language];
        if language != "en" {
            l.push("en")
        }
        l
    } else {
        vec!["en"]
    };
    let flavours: Vec<&str> = if offer.flavours.is_empty() {
        vec![""]
    } else {
        offer.flavours.iter().map(String::as_str).collect()
    };
    for lang in languages {
        let found: Vec<_> = flavours
            .iter()
            .map(|f| {
                let book = offer.book.replace("{lang}", lang).replace("{flavour}", f);
                ((*f).to_owned(), book)
            })
            .filter(|(_, book)| published.contains_key(book))
            .collect();
        if !found.is_empty() {
            return (lang.to_owned(), found);
        }
    }
    (language.to_owned(), vec![])
}
/// The languages Wikipedia is published in, from the names in Kiwix's
/// `wikipedia` folder.
pub(super) fn languages<'a>(published: impl Iterator<Item = &'a String>) -> Vec<String> {
    let wikipedia = DATA
        .offers
        .iter()
        .position(|o| o.id == "wikipedia")
        .unwrap();
    published
        .filter_map(|book| Some(PATTERNS[wikipedia].captures(book)?["lang"].to_owned()))
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect()
}

/// What `recommendation` needs to know about this computer.
pub(super) struct System {
    pub name: String,
    pub family: BTreeSet<String>,
    pub programs: BTreeSet<String>,
}
impl System {
    fn developer(&self) -> bool {
        DEVELOPER_TOOLS.iter().any(|t| self.programs.contains(*t))
    }
}
/// This computer, from `os_release` and the programs `which` finds.
pub(super) fn system_from(os_release: &Path, which: impl Fn(&str) -> bool) -> System {
    let mut release = BTreeMap::new();
    for line in std::fs::read_to_string(os_release)
        .unwrap_or_default()
        .lines()
    {
        if let Some((key, value)) = line.split_once('=') {
            release.insert(
                key.trim().to_owned(),
                value.trim().trim_matches(['"', '\'']).to_owned(),
            );
        }
    }
    let get = |k: &str| release.get(k).map(String::as_str).unwrap_or_default();
    let family = std::iter::once(get("ID"))
        .chain(get("ID_LIKE").split_whitespace())
        .filter(|n| !n.is_empty())
        .map(str::to_lowercase)
        .collect();
    let programs = DATA
        .offers
        .iter()
        .flat_map(|o| o.programs.iter().map(String::as_str))
        .chain(DEVELOPER_TOOLS.iter().copied())
        .filter(|p| which(p))
        .map(str::to_owned)
        .collect();
    let name = [get("NAME"), get("PRETTY_NAME"), "Linux"]
        .into_iter()
        .find(|n| !n.is_empty())
        .unwrap_or("Linux")
        .to_owned();
    System {
        name,
        family,
        programs,
    }
}
pub(super) fn system() -> System {
    system_from(Path::new("/etc/os-release"), |p| {
        files::program(p).is_some()
    })
}
/// Why `offer` suits `computer`, or "".
pub(super) fn recommendation(offer: &Offer, computer: &System) -> String {
    if offer.always {
        return offer.reason.clone();
    }
    if offer.distros.iter().any(|d| computer.family.contains(d)) {
        return offer.reason.replace("{os}", &computer.name);
    }
    if computer.developer() && offer.programs.iter().any(|p| computer.programs.contains(p)) {
        return offer.reason.clone();
    }
    String::new()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_offer_is_complete_and_its_book_leads_back_to_it() {
        assert_eq!(offers().len(), 74);
        let groups: BTreeSet<_> = DATA.groups.iter().map(|g| g.0.clone()).collect();
        for offer in offers() {
            assert!(groups.contains(&offer.group), "{}", offer.id);
            assert!(!offer.title.is_empty() && !offer.description.is_empty());
            let first = offer.flavours.first().map_or("", String::as_str);
            let book = offer
                .book
                .replace("{lang}", "en")
                .replace("{flavour}", first);
            let (found, ..) = matched(&book).unwrap();
            assert_eq!(found.id, offer.id);
            assert!(!offer.always || !offer.reason.is_empty());
        }
    }

    #[test]
    fn books_are_described_by_their_offer_or_their_own_name() {
        assert_eq!(
            describe("wikipedia_de_all_mini"),
            json!({"title":"Wikipedia","edition":"Introductions only","language":"de","offer":"wikipedia"})
        );
        assert_eq!(describe("archlinux_en_all_maxi")["language"], "en");
        assert_eq!(describe("my_notes")["title"], "my notes");
        assert_eq!(
            directory_for("unix.stackexchange.com_en_all"),
            "stack_exchange"
        );
        assert_eq!(directory_for("my_notes"), "");
        let skip = matched("archlinux_en_all_maxi")
            .unwrap()
            .0
            .skip_titles()
            .unwrap();
        assert!(skip.is_match("Pacman (Русский)") && !skip.is_match("Pacman/Tips and tricks"));
    }

    #[test]
    fn editions_come_in_the_language_asked_for_else_in_english() {
        let wikipedia = offers().iter().find(|o| o.id == "wikipedia").unwrap();
        let published: BTreeMap<String, ()> = [
            "wikipedia_en_all_maxi",
            "wikipedia_en_all_nopic",
            "wikipedia_de_all_mini",
        ]
        .map(|b| (b.to_owned(), ()))
        .into();
        let (lang, found) = editions(wikipedia, "de", &published);
        assert_eq!(
            (lang.as_str(), found[0].1.as_str()),
            ("de", "wikipedia_de_all_mini")
        );
        let (lang, found) = editions(wikipedia, "fr", &published);
        assert_eq!(lang, "en");
        assert_eq!(
            found.iter().map(|f| f.0.as_str()).collect::<Vec<_>>(),
            ["nopic", "maxi"]
        );
        assert_eq!(languages(published.keys()), ["de", "en"]);
    }

    #[test]
    fn recommendations_follow_the_distribution_and_the_tools_installed() {
        let dir = tempfile::tempdir().unwrap();
        let release = dir.path().join("os-release");
        std::fs::write(
            &release,
            "NAME=\"CachyOS Linux\"\nID=cachyos\nID_LIKE=arch\n",
        )
        .unwrap();
        let computer = system_from(&release, |p| matches!(p, "git" | "python3" | "rustc"));
        assert_eq!(computer.name, "CachyOS Linux");
        let by = |id: &str| offers().iter().find(|o| o.id == id).unwrap();
        assert_eq!(
            recommendation(by("archlinux"), &computer),
            "This computer runs CachyOS Linux, which the ArchWiki covers."
        );
        assert!(recommendation(by("devdocs-rust"), &computer).contains("Rust"));
        assert_eq!(recommendation(by("askubuntu"), &computer), "");
        let plain = system_from(&dir.path().join("none"), |p| p == "python3");
        assert_eq!(plain.name, "Linux");
        assert_eq!(recommendation(by("devdocs-python"), &plain), "");
        assert!(!recommendation(by("wikipedia"), &plain).is_empty());
    }
}
