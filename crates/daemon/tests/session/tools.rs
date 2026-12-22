//! The file tools of the assistant, used by a scripted model in real requests.
//!
//! Every step goes through the running daemon: the model asks for a tool, a
//! person is asked first where the rules say so, and the test then looks at the
//! disk itself. Linux and Windows run the same steps. Only the Recycle Bin and
//! the rules about Windows paths have tests of their own; the Linux trash is in
//! `contract/file_tools.rs`.
use super::harness::{Daemon, Model, Used, home};
use serde_json::{Value, json};
use std::{fs, path::PathBuf};

struct Desk {
    daemon: Daemon,
    model: Model,
    docs: PathBuf,
}
impl Desk {
    fn new() -> Self {
        let (model, config) = Model::new();
        let root = home();
        // The long form of the name, which the answers use on Windows.
        let docs = happy_bot_platform::disk::canonicalize(root.path())
            .unwrap()
            .join("Documents");
        fs::create_dir(&docs).unwrap();
        Self {
            daemon: Daemon::start(root, &config),
            model,
            docs,
        }
    }
    /// Use a tool that nobody has to be asked about.
    fn quiet(&self, name: &str, args: Value) -> String {
        let used = self.daemon.tool(&self.model, name, &args, "deny");
        assert!(used.ok, "{name} {used:?}");
        assert_eq!(used.asked, "", "{name} asked");
        used.text
    }
    /// Use a tool after a person allowed it.
    fn allowed(&self, name: &str, args: Value) -> String {
        let used = self.daemon.tool(&self.model, name, &args, "allow");
        assert!(used.ok && !used.asked.is_empty(), "{name} {used:?}");
        used.text
    }
    fn refused(&self, name: &str, args: Value) -> String {
        let used: Used = self.daemon.tool(&self.model, name, &args, "allow");
        assert!(!used.ok, "{name} {used:?}");
        used.text
    }
    /// Undo the latest change. Only what removes something is asked about.
    fn undo(&self) {
        let used = self
            .daemon
            .tool(&self.model, "undo_change", &json!({}), "allow");
        assert!(used.ok, "{used:?}");
    }
    fn at(&self, name: &str) -> PathBuf {
        name.split('/')
            .fold(self.docs.clone(), |path, part| path.join(part))
    }
    fn read(&self, name: &str) -> String {
        fs::read_to_string(self.at(name)).unwrap()
    }
}

#[test]
fn text_is_written_edited_and_undone() {
    let d = Desk::new();
    let list = d.at("Trip/packing.txt");
    d.quiet(
        "write_text_file",
        json!({"path":list,"content":"passport\ncharger\n","mode":"create"}),
    );
    d.quiet(
        "write_text_file",
        json!({"path":list,"content":"raincoat\n","mode":"append"}),
    );
    assert_eq!(d.read("Trip/packing.txt"), "passport\ncharger\nraincoat\n");
    d.allowed(
        "edit_text_file",
        json!({"path":list,"old_text":"charger","new_text":"Ladegerät"}),
    );
    assert_eq!(
        d.read("Trip/packing.txt"),
        "passport\nLadegerät\nraincoat\n"
    );
    // Without permission nothing changes.
    let args = json!({"path":list,"content":"gone","mode":"replace"});
    let denied = d.daemon.tool(&d.model, "write_text_file", &args, "deny");
    assert!(denied.asked.contains("replaces the contents"), "{denied:?}");
    assert_eq!(
        d.read("Trip/packing.txt"),
        "passport\nLadegerät\nraincoat\n"
    );
    d.undo();
    assert_eq!(d.read("Trip/packing.txt"), "passport\ncharger\nraincoat\n");
    let log = d.at("log.txt");
    for (text, mode) in [("one\n", "create"), ("two\n", "append")] {
        d.quiet(
            "write_text_file",
            json!({"path":log,"content":text,"mode":mode}),
        );
    }
    d.undo();
    assert_eq!(d.read("log.txt"), "one\n");
    d.undo();
    assert!(!log.exists());
}

#[test]
fn things_are_moved_copied_and_renamed_without_losing_any() {
    let d = Desk::new();
    fs::write(d.at("a.txt"), "first").unwrap();
    fs::write(d.at("b.txt"), "second").unwrap();
    d.quiet("make_directory", json!({"path":d.at("Old/Notes")}));
    let copy = |from: &str, to: &str| json!({"source":d.at(from),"destination":d.at(to)});
    d.quiet("copy_path", copy("a.txt", "Old/Notes"));
    d.quiet("move_path", copy("a.txt", "Old/c.txt"));
    assert_eq!(d.read("Old/Notes/a.txt"), "first");
    assert!(!d.at("a.txt").exists());
    let taken = d.refused("move_path", copy("b.txt", "Old/c.txt"));
    assert!(taken.contains("already exists"), "{taken}");
    assert_eq!(d.read("Old/c.txt"), "first");
    let inside = d.refused("copy_path", copy("Old", "Old/Notes/New"));
    assert!(inside.contains("outside the source folder"), "{inside}");
    // Only the case of the letters changes, which is one file on Windows. Wine
    // leaves the name as it is.
    d.quiet("move_path", copy("b.txt", "B.TXT"));
    let names: Vec<_> = fs::read_dir(&d.docs)
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .collect();
    let named = |name: &str| names.contains(&name.to_owned());
    assert!(named("B.TXT") && !named("b.txt") || wine(), "{names:?}");
    d.undo();
    d.undo();
    assert_eq!(d.read("a.txt"), "first");
    assert_eq!(d.read("b.txt"), "second");
    let pairs = json!({"renames":[copy("a.txt", "2026 a.txt"), copy("b.txt", "2026 b.txt")]});
    d.allowed("rename_paths", pairs);
    assert_eq!(d.read("2026 b.txt"), "second");
}

#[test]
fn folders_and_archives_are_looked_into() {
    let d = Desk::new();
    for (name, text) in [("one.txt", "a\nb\nc\n"), ("two.txt", "a\nB\nc\n")] {
        fs::create_dir_all(d.at("Work")).unwrap();
        fs::write(d.at("Work").join(name), text).unwrap();
    }
    fs::write(d.at("again.txt"), "a\nb\nc\n").unwrap();
    let listing = d.quiet("list_directory", json!({"path":d.docs}));
    assert!(listing.contains("Work") && listing.contains("again.txt"));
    let same = d.quiet("find_duplicates", json!({"folder":d.docs}));
    assert!(same.contains("one.txt") && same.contains("again.txt"));
    assert!(!same.contains("two.txt"), "{same}");
    let found = d.quiet(
        "find_files",
        json!({"folder":d.docs,"extensions":["txt"],"newer_than_days":1}),
    );
    assert!(found.starts_with("3 files match"), "{found}");
    for name in ["trip.zip", "trip.tar.gz"] {
        d.quiet(
            "create_archive",
            json!({"paths":[d.at("Work")],"archive":d.at(name)}),
        );
        let inside = d.quiet("list_archive", json!({"archive":d.at(name)}));
        assert!(inside.contains("Work/two.txt"), "{inside}");
        let out = name.replace('.', "-");
        d.quiet(
            "extract_archive",
            json!({"archive":d.at(name),"destination":d.at(&out)}),
        );
        assert_eq!(d.read(&format!("{out}/Work/two.txt")), "a\nB\nc\n");
    }
    // These two need programs that the test does not give to the daemon on Linux.
    if cfg!(windows) {
        let args = json!({"first":d.at("Work/one.txt"),"second":d.at("Work/two.txt")});
        let changes = d.quiet("compare", args);
        assert!(changes.contains("\n-b\n+B\n"), "{changes}");
        let sizes = d.quiet("disk_usage", json!({"path":d.docs,"scope":"folder"}));
        assert!(sizes.contains("(whole folder)"), "{sizes}");
        let drive = d.quiet("disk_usage", json!({"path":d.docs,"scope":"filesystem"}));
        assert!(drive.contains("(NTFS)") || wine(), "{drive}");
        let hits = d.quiet("search_project", json!({"folder":d.docs,"text":"B"}));
        assert!(hits.contains("two.txt") && !hits.contains("one.txt"));
    }
}
/// Wine answers some questions differently from Windows.
fn wine() -> bool {
    std::env::var_os("WINEPREFIX").is_some()
}

#[test]
fn the_private_folders_stay_closed_to_a_model() {
    let d = Desk::new();
    let settings = super::folder(d.daemon.root.path(), "Settings");
    let before = fs::read(settings.join("config.json")).unwrap();
    let file = settings.join("config.json");
    for (name, args) in [
        (
            "write_text_file",
            json!({"path":file,"content":"{}","mode":"replace"}),
        ),
        (
            "copy_path",
            json!({"source":file,"destination":d.at("copy.json")}),
        ),
        (
            "copy_path",
            json!({"source":d.daemon.root.path(),"destination":d.at("all")}),
        ),
        ("list_directory", json!({"path":settings})),
        (
            "create_archive",
            json!({"paths":[settings],"archive":d.at("a.zip")}),
        ),
    ] {
        let why = d.refused(name, args);
        assert!(why.contains("private"), "{name} {why}");
    }
    assert_eq!(fs::read(file).unwrap(), before);
    assert_eq!(fs::read_dir(&d.docs).unwrap().count(), 0);
}

/// Looking at some paths already does harm on Windows, so these are refused by
/// their spelling. The address is reserved for documentation and answers nobody.
#[cfg(windows)]
#[test]
fn paths_with_a_meaning_to_windows_are_refused() {
    let d = Desk::new();
    fs::write(d.at("a.txt"), "x").unwrap();
    let start = std::time::Instant::now();
    for path in [
        r"\\192.0.2.1\share\a.txt".to_owned(),
        r"//192.0.2.1/share/a.txt".to_owned(),
        r"\\?\UNC\192.0.2.1\share\a.txt".to_owned(),
        r"\\.\C:\a.txt".to_owned(),
        format!("{}:hidden", d.at("a.txt").display()),
        d.at("NUL").display().to_string(),
    ] {
        d.refused(
            "write_text_file",
            json!({"path":path,"content":"y","mode":"create"}),
        );
        d.refused("open_location", json!({"location":path}));
        d.refused("open_folder", json!({"path":path}));
    }
    assert!(start.elapsed().as_secs() < 30, "a server was asked");
    assert_eq!(fs::read_dir(&d.docs).unwrap().count(), 1);
    assert_eq!(d.read("a.txt"), "x");
}

#[cfg(windows)]
#[test]
fn deleted_things_come_back_from_the_recycle_bin() {
    if wine() {
        return;
    }
    let d = Desk::new();
    fs::create_dir(d.at("Café 2026.old")).unwrap();
    for (name, text) in [
        ("Café 2026.old/list.txt", "folder"),
        ("notes.txt.txt", "file"),
        ("archive.tar.gz", "archive"),
        ("README", "no extension"),
    ] {
        fs::write(d.at(name), text).unwrap();
    }
    for name in ["Café 2026.old", "notes.txt.txt", "archive.tar.gz", "README"] {
        let path = d.at(name);
        d.allowed("trash_path", json!({"path":path}));
        assert!(!path.exists(), "{name}");
        let listed = d.quiet("list_trash", json!({"contains":name}));
        assert!(
            listed.lines().any(|line| line == path.to_str().unwrap()),
            "{name} is not in {listed}"
        );
        d.undo();
        assert!(path.exists(), "{name}");
        let listed = d.quiet("list_trash", json!({"contains":path}));
        assert!(listed.starts_with("Nothing"), "{listed}");
    }
    assert_eq!(d.read("Café 2026.old/list.txt"), "folder");
    assert_eq!(d.read("notes.txt.txt"), "file");
    // The newest of two with the same name comes back, and replaces nothing.
    let path = d.at("README");
    for text in ["older", "newer"] {
        fs::write(&path, text).unwrap();
        d.allowed("trash_path", json!({"path":path}));
    }
    d.quiet("restore_from_trash", json!({"original_path":path}));
    assert_eq!(d.read("README"), "newer");
    let taken = d.refused("restore_from_trash", json!({"original_path":path}));
    assert!(taken.contains("already"), "{taken}");
    fs::remove_file(&path).unwrap();
    d.quiet("restore_from_trash", json!({"original_path":path}));
    assert_eq!(d.read("README"), "older");
}
