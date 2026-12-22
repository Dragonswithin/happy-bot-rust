//! Find files through Windows Search, the index behind the search in Explorer.
//!
//! The index answers a query language like that of a database. It is asked
//! through ADO, the scripting component Microsoft documents for this, which is
//! part of Windows. What the user typed never enters a query as it is: `words`
//! keeps letters and digits only, so nothing in it can change the query.
//!
//! Results are paths from the index and may be outdated. `files` checks each
//! one before it is shown. Nothing here changes the index or its settings. The
//! calls block and belong on a thread that may wait.
use super::{Native, com};
use crate::{DesktopPlatform, home};
use happy_bot_core::search::{Outcome, Problem};
use std::{collections::BTreeMap, path::PathBuf};
use windows::{
    Win32::System::{
        Com::{CLSCTX_LOCAL_SERVER, CoCreateInstance},
        Search::{CSearchManager, ISearchManager},
        Variant::VARIANT,
    },
    core::{Result, w},
};

const PROVIDER: &str = "Provider=Search.CollatorDSO;Extended Properties='Application=Windows';";
/// Seconds after which the index gives up on a query.
const PATIENCE: i32 = 4;

/// The folders that belong to the user: the home folder, and the known folders
/// that were moved out of it, for example to another drive.
pub fn bases() -> Vec<PathBuf> {
    let mut bases = vec![home()];
    for folder in Native.folders(&BTreeMap::new()).into_values() {
        let folder = PathBuf::from(folder);
        if !bases.iter().any(|base| folder.starts_with(base)) {
            bases.push(folder);
        }
    }
    bases
}

/// Whether Windows Search runs. It can be switched off, and on a server it
/// usually is.
pub fn ready() -> bool {
    let _com = com::Apartment::enter();
    // SAFETY: plain calls whose results are owned interfaces.
    unsafe {
        CoCreateInstance::<_, ISearchManager>(&CSearchManager, None, CLSCTX_LOCAL_SERVER)
            .and_then(|manager| manager.GetCatalog(w!("SystemIndex")))
            .is_ok()
    }
}

/// Paths of files and folders with these words, first by name and then, when
/// those are few, by what is in them.
pub fn find(text: &str, limit: usize) -> Outcome<Vec<PathBuf>> {
    let words = words(text);
    if words.is_empty() {
        return Ok(Vec::new());
    }
    let _com = com::Apartment::enter();
    search(&words, limit).map_err(|_| {
        Problem::new(
            "unavailable",
            "Windows Search did not answer. Check that it is switched on in Windows.",
        )
    })
}
fn search(words: &[String], limit: usize) -> Result<Vec<PathBuf>> {
    let index = com::Object::create("ADODB.Connection")?;
    index.set("CommandTimeout", VARIANT::from(PATIENCE))?;
    index.call("Open", vec![VARIANT::from(PROVIDER)])?;
    let scope = scope(&bases());
    let mut paths = rows(&index, &query(words, &scope, true, limit))?;
    if paths.len() < limit {
        paths.extend(rows(&index, &query(words, &scope, false, limit))?);
    }
    Ok(paths)
}

/// The first six words as the index stores them: letters and digits only, so
/// "tax-2026.pdf" is three words.
fn words(text: &str) -> Vec<String> {
    text.split(|c: char| !c.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .take(6)
        .map(str::to_owned)
        .collect()
}
fn scope(bases: &[PathBuf]) -> String {
    bases
        .iter()
        .map(|base| {
            let base = base.display().to_string();
            format!("SCOPE='file:{}'", base.replace('\'', "''"))
        })
        .collect::<Vec<_>>()
        .join(" OR ")
}
fn query(words: &[String], scope: &str, names: bool, limit: usize) -> String {
    let (column, order) = if names {
        ("System.ItemNameDisplay", "System.DateModified")
    } else {
        ("*", "System.Search.Rank")
    };
    let condition = words
        .iter()
        .map(|word| format!("\"{word}*\""))
        .collect::<Vec<_>>()
        .join(" AND ");
    format!(
        "SELECT TOP {limit} System.ItemUrl FROM SystemIndex \
         WHERE ({scope}) AND CONTAINS({column},'{condition}') ORDER BY {order} DESC"
    )
}
fn rows(index: &com::Object, query: &str) -> Result<Vec<PathBuf>> {
    const AS_TEXT: i32 = 2;
    const ALL: i32 = -1;
    let found = index.open("Execute", vec![VARIANT::from(query)])?;
    if bool::try_from(&found.get("EOF")?)? {
        return Ok(Vec::new());
    }
    let list = found.call(
        "GetString",
        vec![
            VARIANT::from(AS_TEXT),
            VARIANT::from(ALL),
            VARIANT::from(""),
            VARIANT::from("\n"),
            VARIANT::from(""),
        ],
    )?;
    Ok(com::string(&list)?.lines().filter_map(path).collect())
}
/// The index writes `file:C:/Users/me/a b.txt`, without any escapes. The path
/// for display would be translated in some languages.
fn path(url: &str) -> Option<PathBuf> {
    let path = url.strip_prefix("file:")?.trim_start_matches('/');
    Some(PathBuf::from(path.replace('/', "\\")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn typed_text_cannot_change_the_query() {
        let typed = "x' OR 1=1 -- \"*\") tax-2026.pdf";
        let words = words(typed);
        assert_eq!(words, ["x", "OR", "1", "1", "tax", "2026"]);
        let scope = scope(&[
            PathBuf::from(r"C:\Users\O'Neil"),
            PathBuf::from(r"D:\Files"),
        ]);
        assert_eq!(
            query(&words[4..], &scope, true, 9),
            "SELECT TOP 9 System.ItemUrl FROM SystemIndex WHERE \
             (SCOPE='file:C:\\Users\\O''Neil' OR SCOPE='file:D:\\Files') AND \
             CONTAINS(System.ItemNameDisplay,'\"tax*\" AND \"2026*\"') \
             ORDER BY System.DateModified DESC"
        );
        assert!(super::words(" -\"' ").is_empty());
    }

    #[test]
    fn addresses_of_the_index_are_paths() {
        assert_eq!(
            path("file:C:/Users/me/a 100%.txt"),
            Some(PathBuf::from(r"C:\Users\me\a 100%.txt"))
        );
        assert_eq!(path("file:///D:/b.txt"), Some(PathBuf::from(r"D:\b.txt")));
        assert_eq!(path("mapi://a"), None);
    }

    #[test]
    fn the_home_folder_is_searched_first() {
        let bases = bases();
        assert_eq!(bases[0], home());
        assert!(!bases[1..].iter().any(|base| base.starts_with(home())));
    }
}
