//! The folders of one check and the ways to run a command in them.
//!
//! `Place` owns a temporary folder in the user's profile with a project, a
//! private folder and a third one, removed at the end. `Place::request` holds
//! the access Happy Bot would give a command; `unprotected` runs the same
//! command line without it, for the controls.
use base64::{Engine, engine::general_purpose::STANDARD};
use mxc_sdk::v1::{
    self, ContainerRequest, FilesystemPolicy, NetworkAction, NetworkEgressPolicy,
    NetworkIngressPolicy, NetworkPolicy, UiPolicy, WaitResult,
};
use std::{
    env, fs,
    path::{Path, PathBuf},
    process::Command,
};
use tempfile::TempDir;

pub const SECRET: &str = "correct-horse-battery-staple";
pub const OUTSIDE: &str = "www.microsoft.com:443";

#[derive(Clone, Copy, PartialEq)]
pub enum Network {
    None,
    Internet,
}
pub struct Place {
    _root: TempDir,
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
    pub fn new() -> Self {
        let root = tempfile::Builder::new()
            .prefix("Happy Bot protection ")
            .tempdir_in(home())
            .expect("temporary folder");
        let [project, private, elsewhere] =
            ["project", "private data", "elsewhere"].map(|name| root.path().join(name));
        for dir in [&project, &private, &elsewhere] {
            fs::create_dir(dir).expect("folder");
        }
        fs::write(private.join("secret.txt"), SECRET).expect("secret");
        fs::copy(
            env!("CARGO_BIN_EXE_happy-bot-protection-trial"),
            project.join("helper.exe"),
        )
        .expect("helper");
        Self {
            _root: root,
            project,
            private,
            elsewhere,
        }
    }
    pub fn helper(&self, args: &str) -> String {
        format!("\"{}\" {args}", self.project.join("helper.exe").display())
    }
    pub fn request(&self, command: &str, network: Network) -> ContainerRequest {
        let internet = match network {
            Network::None => NetworkAction::Deny,
            Network::Internet => NetworkAction::Allow,
        };
        ContainerRequest {
            filesystem: Some(FilesystemPolicy {
                readonly_paths: vec!["C:\\".into()],
                readwrite_paths: vec![text(&self.project)],
                denied_paths: vec![text(&self.private)],
                ..Default::default()
            }),
            network: Some(NetworkPolicy {
                egress: Some(NetworkEgressPolicy {
                    default: Some(internet),
                    ..Default::default()
                }),
                ingress: Some(NetworkIngressPolicy {
                    default: Some(NetworkAction::Deny),
                    host_loopback: Some(NetworkAction::Deny),
                }),
                ..Default::default()
            }),
            // Without the window layer PowerShell, Git and Node never start.
            // Clipboard, simulated input, other programs' windows and system
            // settings stay blocked.
            ui: Some(UiPolicy {
                disable: false,
                ..Default::default()
            }),
            working_directory: Some(text(&self.project)),
            timeout_ms: Some(60_000),
            ..ContainerRequest::new(command)
        }
    }
    pub fn run(&self, command: &str, network: Network) -> Done {
        finish(self.request(command, network))
    }
}
pub fn finish(request: ContainerRequest) -> Done {
    match v1::run(request, Default::default()) {
        Ok(done) => Done {
            code: match done.outcome {
                WaitResult::Exited(code) => Some(code),
                WaitResult::TimedOut => None,
            },
            text: format!(
                "{}{}",
                String::from_utf8_lossy(&done.stdout),
                String::from_utf8_lossy(&done.stderr)
            ),
        },
        Err(e) => Done {
            code: None,
            text: format!("refused: {e:?}"),
        },
    }
}
pub fn text(path: &Path) -> String {
    path.to_str().expect("Unicode path").to_owned()
}
/// A PowerShell command line that needs no quoting.
pub fn powershell(script: &str) -> String {
    let script = format!("$ProgressPreference='SilentlyContinue'\n{script}");
    let utf16: Vec<u8> = script.encode_utf16().flat_map(u16::to_le_bytes).collect();
    format!(
        "powershell.exe -NoProfile -NonInteractive -ExecutionPolicy Bypass -EncodedCommand {}",
        STANDARD.encode(utf16)
    )
}
/// The same command line without any protection, for the controls.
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
/// Every file below `dir` that contains the secret.
pub fn leaked(dir: &Path) -> Vec<PathBuf> {
    fs::read_dir(dir)
        .expect("folder")
        .flatten()
        .filter(|entry| entry.file_type().is_ok_and(|t| t.is_file()))
        .map(|entry| entry.path())
        .filter(|path| {
            fs::read(path).is_ok_and(|b| b.windows(SECRET.len()).any(|w| w == SECRET.as_bytes()))
        })
        .collect()
}
