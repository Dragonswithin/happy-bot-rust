//! The setup check (`GET /check`) against an isolated daemon.
//!
//! `check_row` picks one named row of the report and is shared with the
//! routine tests. The File search cases replace `kreadconfig6` on the test's
//! PATH with a script that answers only for the setting KDE itself reads
//! before it starts its indexer, so no real KDE configuration is touched and a
//! question about any other key would look like an index that is on.
use super::turns::utility;
use super::*;

pub(super) fn check_row(d: &Daemon, name: &str) -> Value {
    let report = d.get("/check");
    report["checks"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["name"] == name)
        .unwrap()
        .clone()
}

/// A daemon whose file search uses the built-in `index`.
fn searching(index: &str) -> Daemon {
    let root = make_root();
    fs::write(
        root.path().join("config/happy-bot/config.json"),
        json!({
            "tool_servers":{"files":{"command":"/unused/happy-bot","args":["file-index-serve","--index",index],"read_only":true}},
            "roles":{"file_search":{"server":"files","tool":"find_files"}}
        })
        .to_string(),
    )
    .unwrap();
    Daemon::start(root)
}
/// Make KDE's settings reader run `answer` when asked whether the index is on.
/// Its last argument is the text to print for a setting that is not there.
fn setting(d: &Daemon, answer: &str) {
    utility(
        &d.root,
        "kreadconfig6",
        &format!(
            r#"for fallback; do :; done
case "$*" in
"--file baloofilerc --group Basic Settings --key Indexing-Enabled --default "*) {answer} ;;
*) exit 1 ;;
esac"#
        ),
    );
}

#[test]
fn a_switched_off_kde_index_is_reported_with_its_fix() {
    let d = searching("kde");
    // Without KDE's settings reader nothing is known, so nothing is reported.
    assert_eq!(check_row(&d, "File search")["ok"], true);
    for off in ["echo false", "echo False", "echo off", "echo 0"] {
        setting(&d, off);
        let row = check_row(&d, "File search");
        assert_eq!(row["ok"], false, "{off}: {row}");
        assert!(row["detail"].as_str().unwrap().contains("switched off"));
        assert!(row["fix"].as_str().unwrap().contains("balooctl6 enable"));
    }
    // KDE indexes unless told not to, so a missing setting means on.
    for on in ["echo true", r#"echo "$fallback""#, "exit 1"] {
        setting(&d, on);
        let row = check_row(&d, "File search");
        assert_eq!(row["ok"], true, "{on}: {row}");
        assert_eq!(row["fix"], "");
    }
}

#[test]
fn other_indexes_ignore_the_kde_setting() {
    let d = searching("folders");
    setting(&d, "echo false");
    assert_eq!(check_row(&d, "File search")["ok"], true);
}
