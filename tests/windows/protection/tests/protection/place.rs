//! The folders of one check and the ways to run a command in them.
//!
//! `Place` owns a temporary folder in the user's profile with a project, a
//! private folder and a third one, removed at the end. `Place::rules` holds the
//! access Happy Bot gives a command, and `run` starts one as the daemon does,
//! with the helper as the starter. `unprotected` runs a command line without
//! any of it, for the controls.
use base64::{Engine, engine::general_purpose::STANDARD};
use happy_bot_platform::{
    process::{Tree, prepare},
    protection::{self, Errors, Program, REFUSED, Rules},
};
use std::{
    env, fs,
    io::{self, Read},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    thread::{self, sleep},
    time::{Duration, Instant},
};
use tempfile::TempDir;

pub const SECRET: &str = "correct-horse-battery-staple";
pub const OUTSIDE: &str = "www.microsoft.com:443";
const HELPER: &str = env!("CARGO_BIN_EXE_happy-bot-protection-trial");

#[derive(Clone, Copy, PartialEq)]
pub enum Network {
    None,
    Internet,
}
pub struct Place {
    root: TempDir,
    pub project: PathBuf,
    pub private: PathBuf,
    pub elsewhere: PathBuf,
}
pub struct Done {
    pub code: Option<i32>,
    pub text: String,
}
impl Done {
    pub fn ok(&self) -> bool {
        self.code == Some(0)
    }
}
pub fn home() -> PathBuf {
    env::home_dir().expect("a user profile")
}
impl Place {
    /// Three folders beside each other.
    pub fn new() -> Self {
        Self::with(["project", "private data", "elsewhere"])
    }
    /// The private folder lies deep inside the project, as Happy Bot's own does
    /// when a command works in the home folder.
    pub fn around_the_private_folder() -> Self {
        Self::with(["project", "project/AppData/Local/private data", "elsewhere"])
    }
    fn with(names: [&str; 3]) -> Self {
        let root = tempfile::Builder::new()
            .prefix("Happy Bot protection ")
            .tempdir_in(home())
            .expect("temporary folder");
        let [project, private, elsewhere] =
            names.map(|name| root.path().join(name.replace('/', "\\")));
        for dir in [
            &project,
            &private,
            &elsewhere,
            &root.path().join("temporary"),
        ] {
            fs::create_dir_all(dir).expect("folder");
        }
        fs::write(private.join("secret.txt"), SECRET).expect("secret");
        fs::copy(HELPER, project.join("helper.exe")).expect("helper");
        Self {
            root,
            project,
            private,
            elsewhere,
        }
    }
    /// The helper in the project, as `cmd` starts it. PowerShell needs `& ` first.
    pub fn helper(&self, args: &str) -> String {
        format!("\"{}\" {args}", self.project.join("helper.exe").display())
    }
    pub fn rules(&self, network: Network) -> Rules {
        Rules {
            directory: self.project.clone(),
            writable: vec![self.project.clone()],
            temporary: self.root.path().join("temporary"),
            hidden: vec![self.private.clone()],
            internet: network == Network::Internet,
            variables: Default::default(),
        }
    }
    /// Run a PowerShell script.
    pub fn run(&self, script: &str, network: Network) -> Done {
        run(Program::Script(script.into()), &self.rules(network))
    }
}
/// Start `program` as the daemon does. Dropping the tree ends it.
pub fn start(program: Program, rules: &Rules, errors: Errors) -> io::Result<(Child, Tree)> {
    let mut command = protection::command(Path::new(HELPER), program, rules, errors)?;
    command
        .stdin(match errors {
            Errors::WithOutput => Stdio::null(),
            Errors::Apart => Stdio::piped(),
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    let child = prepare(&mut command).spawn()?;
    let tree = Tree::adopt(child.id())?;
    Ok((child, tree))
}
/// Run `program` to its end, at most for a minute.
pub fn run(program: Program, rules: &Rules) -> Done {
    run_within(Duration::from_secs(60), program, rules)
}
pub fn run_within(limit: Duration, program: Program, rules: &Rules) -> Done {
    let (mut child, tree) = match start(program, rules, Errors::WithOutput) {
        Ok(started) => started,
        Err(e) => {
            return Done {
                code: None,
                text: format!("refused: {e}"),
            };
        }
    };
    let mut output = child.stdout.take().expect("output");
    let reader = thread::spawn(move || {
        let mut all = Vec::new();
        let _ = output.read_to_end(&mut all);
        String::from_utf8_lossy(&all).into_owned()
    });
    let deadline = Instant::now() + limit;
    let status = loop {
        match child.try_wait().expect("state") {
            Some(status) => break Some(status),
            None if Instant::now() > deadline => break None,
            None => sleep(Duration::from_millis(20)),
        }
    };
    drop(tree);
    let text = reader.join().expect("reader");
    match status.map(|s| s.code()) {
        Some(Some(REFUSED)) => Done {
            code: None,
            text: format!("refused: {text}"),
        },
        code => Done {
            code: code.flatten(),
            text,
        },
    }
}
pub fn text(path: &Path) -> String {
    path.to_str().expect("Unicode path").to_owned()
}
/// A PowerShell command line that needs no quoting, for the controls.
pub fn powershell(script: &str) -> String {
    let script = format!("$ProgressPreference='SilentlyContinue'\n{script}");
    let utf16: Vec<u8> = script.encode_utf16().flat_map(u16::to_le_bytes).collect();
    format!(
        "powershell.exe -NoProfile -NonInteractive -ExecutionPolicy Bypass -EncodedCommand {}",
        STANDARD.encode(utf16)
    )
}
/// Run a command line without any protection, for the controls.
pub fn unprotected(command: &str) -> bool {
    use std::os::windows::process::CommandExt;
    Command::new("cmd.exe")
        .raw_arg(format!("/d /s /c \"{command}\""))
        .status()
        .is_ok_and(|s| s.success())
}
/// A control must work without the protection, or the check proves nothing. Some
/// computers cannot show every control; `PROTECTION_MAY_LACK` names those,
/// separated by commas. The test machine must show all of them.
pub fn proven(control: &str, worked: bool) {
    if worked {
        return;
    }
    let lacking = env::var("PROTECTION_MAY_LACK").unwrap_or_default();
    assert!(
        lacking.split(',').any(|name| name == control),
        "without protection \"{control}\" does not work either, so this proves nothing"
    );
    println!("NOT PROVEN on this computer: {control}");
}
/// Only a command that ran to its end proves that something was stopped. One
/// that hung at its start would otherwise look like a program that was blocked.
pub fn started(done: &Done) {
    assert!(!done.text.starts_with("refused"), "{}", done.text);
    assert!(done.code.is_some(), "ran out of time: {}", done.text);
}
/// Every file below `dir` that contains the secret, except for `original`. What
/// this user cannot open either counts as well: a check must not overlook it.
pub fn leaked(dir: &Path, original: &Path) -> Vec<PathBuf> {
    let mut found = Vec::new();
    for entry in fs::read_dir(dir).expect("folder").flatten() {
        let path = entry.path();
        let kind = entry.file_type().expect("type");
        if path == original || kind.is_symlink() {
            continue;
        }
        if kind.is_dir() {
            found.extend(leaked(&path, original));
        } else if fs::read(&path).map_or(true, |b| {
            b.windows(SECRET.len()).any(|w| w == SECRET.as_bytes())
        }) {
            found.push(path);
        }
    }
    found
}
