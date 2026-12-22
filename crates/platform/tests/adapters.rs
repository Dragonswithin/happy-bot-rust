//! The same promises on every system: private files, links, whole process
//! trees and the session folder.
//!
//! Runs natively on Linux and Windows. Each test works in its own temporary
//! folder and starts only this test program again, which then plays the role
//! named in `ADAPTER_ROLE`. A role is no test on its own and passes at once.
use happy_bot_platform::{
    SessionDir, disk,
    process::{Tree, detach, prepare},
};
use std::{
    env,
    fs::{self, File, OpenOptions},
    io::Write,
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    thread::sleep,
    time::{Duration, Instant},
};

fn place() -> (tempfile::TempDir, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    // The system's temporary folder may be reached through a link.
    let path = disk::canonicalize(dir.path()).unwrap().join("private");
    disk::private_dir(&path).unwrap();
    (dir, path)
}
fn new_file(path: &Path) -> File {
    let mut options = OpenOptions::new();
    disk::private(options.create_new(true).read(true).write(true))
        .open(path)
        .unwrap()
}
/// Let everyone read, or also change, one file.
fn share(path: &Path, change: bool) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = if change { 0o666 } else { 0o644 };
        fs::set_permissions(path, fs::Permissions::from_mode(mode)).unwrap();
    }
    #[cfg(windows)]
    {
        // S-1-1-0 is Everyone, whatever the language of Windows.
        let rights = if change { "*S-1-1-0:M" } else { "*S-1-1-0:R" };
        let mut grant = Command::new("icacls");
        let done = grant.arg(path).args(["/grant", rights]).output().unwrap();
        assert!(done.status.success());
    }
}
/// False when this account may not create links, as on a default Windows.
fn link(target: &Path, at: &Path) -> bool {
    #[cfg(unix)]
    return std::os::unix::fs::symlink(target, at).is_ok();
    #[cfg(windows)]
    return std::os::windows::fs::symlink_file(target, at).is_ok();
}

#[test]
fn private_entries_belong_to_this_user_alone() {
    let (_dir, path) = place();
    disk::private_dirs(&path.join("a/b/c")).unwrap();
    disk::private_dirs(&path.join("a/b/c")).unwrap();
    assert!(disk::private_dir(&path.join("a")).is_err());
    let file = new_file(&path.join("a/b/c/note.txt"));
    for entry in ["", "a", "a/b/c", "a/b/c/note.txt"] {
        let facts = disk::facts_at(&path.join(entry)).unwrap();
        assert!(facts.mine && facts.private && facts.guarded, "{entry}");
    }
    assert_eq!(
        disk::facts(&file).unwrap(),
        disk::facts_at(&path.join("a/b/c/note.txt")).unwrap()
    );
}

#[test]
fn shared_files_are_recognized_and_can_be_made_private() {
    let (_dir, path) = place();
    let note = path.join("note.txt");
    drop(new_file(&note));
    share(&note, false);
    let facts = disk::facts_at(&note).unwrap();
    assert!(!facts.private && facts.guarded && facts.mine);
    share(&note, true);
    let facts = disk::facts_at(&note).unwrap();
    assert!(!facts.private && !facts.guarded);
    disk::make_private(&note).unwrap();
    assert!(disk::facts_at(&note).unwrap().private);
}

#[test]
fn a_file_is_known_by_its_identity() {
    let (_dir, path) = place();
    let (one, two) = (path.join("one"), path.join("two"));
    drop(new_file(&one));
    drop(new_file(&two));
    let before = disk::facts_at(&one).unwrap();
    assert_eq!(before.links, 1);
    assert_ne!(before.file, disk::facts_at(&two).unwrap().file);
    fs::hard_link(&one, path.join("three")).unwrap();
    let after = disk::facts_at(&path.join("three")).unwrap();
    assert_eq!((after.volume, after.file), (before.volume, before.file));
    assert_eq!(after.links, 2);
}

#[test]
fn only_ordinary_files_are_opened() {
    let (_dir, path) = place();
    let note = path.join("note.txt");
    new_file(&note).write_all(b"hello").unwrap();
    let read = |path: &Path| disk::open_plain(OpenOptions::new().read(true), path);
    let file = read(&note).unwrap();
    let mut buffer = [0; 3];
    assert_eq!(disk::read_at(&file, &mut buffer, 2).unwrap(), 3);
    assert_eq!(&buffer, b"llo");
    assert!(read(&path).is_err());
    assert!(read(&path.join("missing")).is_err());
    if link(&note, &path.join("link")) {
        assert!(read(&path.join("link")).is_err());
    } else {
        println!("This account may not create links, so none was tested.");
    }
}

#[test]
fn a_new_name_never_replaces_a_file() {
    let (_dir, path) = place();
    let (one, two) = (path.join("one"), path.join("two"));
    fs::write(&one, "one").unwrap();
    fs::write(&two, "two").unwrap();
    assert!(disk::rename_new(&one, &two).is_err());
    assert_eq!(fs::read_to_string(&two).unwrap(), "two");
    disk::rename_new(&one, &path.join("three")).unwrap();
    disk::sync_dir(&path).unwrap();
    assert!(!one.exists());
    let space = disk::space(&path).unwrap();
    assert!(space.free > 0 && space.free <= space.total);
}

#[test]
fn the_session_folder_has_one_owner_and_private_files() {
    let (_dir, path) = place();
    let mut session = SessionDir::open(&path).unwrap();
    assert!(session.is_private().unwrap());
    session.lock().unwrap();
    assert!(SessionDir::open(&path).unwrap().lock().is_err());
    session.create(".new").unwrap().write_all(b"abc").unwrap();
    assert!(session.create(".new").is_err());
    session.rename(".new", "token").unwrap();
    let (file, bytes) = session.read("token").unwrap();
    assert_eq!(bytes, b"abc");
    assert!(SessionDir::publisher_alive(std::process::id(), &file).unwrap());
    assert!(session.read("lock").is_err());
    // A replacement appears in one step, also while the old file is open.
    session.create(".new").unwrap().write_all(b"def").unwrap();
    session.rename(".new", "token").unwrap();
    assert_eq!(session.read("token").unwrap().1, b"def");
    drop(file);
    share(&path.join("token"), false);
    assert!(session.read("token").is_err());
    session.remove("token").unwrap();
    assert_eq!(
        session.read("token").unwrap_err().kind(),
        std::io::ErrorKind::NotFound
    );
    drop(session);
    // A program that another test is starting holds a copy of every open file,
    // this lock too, until its own code runs.
    let start = Instant::now();
    while let Err(error) = SessionDir::open(&path).unwrap().lock() {
        assert!(start.elapsed() < Duration::from_secs(5), "{error}");
        sleep(Duration::from_millis(10));
    }
}

/// Start this test program again in the given role.
fn role(name: &str, folder: &Path) -> Command {
    let mut command = Command::new(env::current_exe().unwrap());
    command
        .args(["--exact", "roles", "--nocapture"])
        .env("ADAPTER_ROLE", name)
        .env("ADAPTER_FOLDER", folder)
        .stdin(Stdio::null())
        .stdout(Stdio::null());
    command
}
#[test]
fn roles() {
    let Ok(role_name) = env::var("ADAPTER_ROLE") else {
        return;
    };
    let folder = PathBuf::from(env::var_os("ADAPTER_FOLDER").unwrap());
    match role_name.as_str() {
        // A program whose child does the work.
        "parent" => {
            let mut child = role("beat", &folder).spawn().unwrap();
            child.wait().unwrap();
        }
        // A program that leaves its child behind.
        "launcher" => {
            #[expect(clippy::zombie_processes, reason = "leaving it behind is the test")]
            detach(&mut role("beat", &folder)).spawn().unwrap();
        }
        // Write until somebody ends this process, at most for a minute.
        _ => {
            for count in 0..1200 {
                if fs::write(folder.join("beat"), count.to_string()).is_err() {
                    return;
                }
                sleep(Duration::from_millis(50));
            }
        }
    }
}
fn beating(folder: &Path) -> bool {
    let read = || fs::read(folder.join("beat")).unwrap_or_default();
    let (before, start) = (read(), Instant::now());
    while start.elapsed() < Duration::from_millis(1500) {
        sleep(Duration::from_millis(50));
        let now = read();
        if !now.is_empty() && now != before {
            return true;
        }
    }
    false
}
fn wait_for_beat(folder: &Path) {
    let start = Instant::now();
    while !beating(folder) {
        assert!(start.elapsed() < Duration::from_secs(20), "never started");
    }
}
fn start(name: &str, folder: &Path) -> (Child, Tree) {
    let child = prepare(&mut role(name, folder)).spawn().unwrap();
    let tree = Tree::adopt(child.id()).unwrap();
    (child, tree)
}

#[test]
fn ending_a_tree_ends_every_child() {
    for how in ["kill", "ask", "drop"] {
        let (_dir, path) = place();
        let (mut child, tree) = start("parent", &path);
        wait_for_beat(&path);
        match how {
            "kill" => tree.kill(),
            "ask" => tree.ask(),
            _ => drop(tree),
        }
        assert!(!child.wait().unwrap().success(), "{how}");
        assert!(!beating(&path), "{how} left a child running");
    }
}

#[test]
fn a_released_tree_leaves_what_it_started() {
    let (_dir, path) = place();
    let (mut child, tree) = start("launcher", &path);
    assert!(child.wait().unwrap().success());
    wait_for_beat(&path);
    tree.release();
    assert!(beating(&path));
    // The role ends by itself, but a test should not leave it running. It may
    // write once more between the two calls.
    let beat = path.join("beat");
    while fs::create_dir(&beat).is_err() {
        let _ = fs::remove_file(&beat);
    }
    assert!(!beating(&path));
}

#[test]
fn a_replaced_file_keeps_who_may_use_it() {
    let (_dir, place) = place();
    let (old, new) = (place.join("letter"), place.join("draft"));
    new_file(&old).write_all(b"before").unwrap();
    share(&old, false);
    let shared = disk::facts_at(&old).unwrap();
    assert!(!shared.private && shared.guarded);
    let mut draft = new_file(&new);
    draft.write_all(b"after").unwrap();
    disk::keep_access(&old, &draft).unwrap();
    drop(draft);
    disk::replace(&new, &old).unwrap();
    let now = disk::facts_at(&old).unwrap();
    assert_eq!(fs::read(&old).unwrap(), b"after");
    assert_eq!((now.private, now.guarded), (false, true));
    assert!(!new.exists());
}

#[test]
fn a_stamp_notices_every_write() {
    let (_dir, place) = place();
    let path = place.join("notes");
    let mut file = new_file(&path);
    file.write_all(b"one").unwrap();
    file.sync_all().unwrap();
    let before = disk::stamp(&path).unwrap();
    assert!(before.is_file());
    assert_eq!(disk::stamp_of(&file), Some(before));
    assert_eq!(disk::stamp(&path).unwrap().to_string(), before.to_string());
    sleep(Duration::from_millis(30));
    file.write_all(b"two").unwrap();
    file.sync_all().unwrap();
    assert_ne!(disk::stamp(&path), Some(before));
    assert!(!disk::stamp(&place).unwrap().is_file());
    assert!(disk::stamp(&place.join("missing")).is_none());
}

#[test]
fn a_folder_holds_what_the_disk_says() {
    let (_dir, place) = place();
    let inside = place.join("a").join("b");
    assert!(disk::within(&inside, &place) && disk::within(&place, &place));
    assert!(!disk::within(&place, &inside));
    let sibling = place.with_file_name("private-too");
    assert!(!disk::within(&sibling, &place));
    // Windows opens the same folder whatever the case, Linux another one.
    let shouted = PathBuf::from(inside.to_str().unwrap().to_uppercase());
    assert_eq!(disk::within(&shouted, &place), cfg!(windows));
    #[cfg(windows)]
    {
        let long = PathBuf::from(format!(r"\\?\{}", inside.display()));
        assert!(disk::within(&long, &place));
        assert!(disk::within(
            Path::new(r"C:\ÄPFEL\x"),
            Path::new(r"c:\äpfel")
        ));
    }
}

/// A script that reads the output of `happy-bot start` must not wait for the daemon.
#[test]
fn an_independent_program_does_not_keep_the_output_open() {
    let (_dir, path) = place();
    let mut launcher = role("launcher", &path);
    launcher.stdout(Stdio::piped());
    let (send, ended) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let launcher = launcher.spawn().unwrap();
        send.send(launcher.wait_with_output().unwrap().status.success())
    });
    let ended = ended.recv_timeout(Duration::from_secs(20));
    assert_eq!(ended, Ok(true), "the output stayed open");
    wait_for_beat(&path);
}
