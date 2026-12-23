//! Run a program inside Windows' own isolation, or not at all.
//!
//! `command` makes the command line of the starter: a program of Happy Bot whose
//! `main` calls `serve` first. The caller starts it like any other program
//! (`process::prepare`, `Tree::adopt`), reads its output and gets the exit code
//! of the isolated program. Ending the tree ends everything in it. `REFUSED`
//! means that nothing ran, and the output says why.
//!
//! `Rules` name what the program may do. Windows enforces them for every process
//! it starts, through Microsoft's `mxc-sdk`, which changes no access list, so
//! nothing is left behind. There is no weaker way: a rule that cannot be
//! enforced refuses the program. The rules in short: it reads local drives,
//! changes only `writable` and `temporary`, never sees `hidden`, and reaches the
//! internet only with `internet`. Services of this computer, the user's
//! desktop, clipboard and other programs stay out of reach.
//!
//! `starter` holds the two steps of the starter, `environment` the variables an
//! isolated program gets, `programs` finds the file a command line means, and
//! `index` spares PowerShell a long search for its commands. The cargo
//! feature `commands`, which the daemon has by default, compiles this module, see
//! docs/WINDOWS.md. `tests/windows/protection` attacks it with hostile commands.
mod environment;
pub mod index;
mod programs;
mod starter;
use mxc_sdk::v1::{self, ContainerRequest};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    io,
    path::{Path, PathBuf},
    process::Command,
    sync::OnceLock,
};
use windows::Win32::System::SystemInformation::GetSystemDirectoryW;

/// The starter's exit code when it did not run the program ("HB" and a one).
pub const REFUSED: i32 = 0x4842_0001;
/// Windows takes 32,767 characters for a command line and for one variable.
const LONGEST: usize = 32_000;

/// What an isolated program may do.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Rules {
    /// Where it starts. Naming a folder here does not make it writable.
    pub directory: PathBuf,
    /// Folders it may change, with everything in them.
    pub writable: Vec<PathBuf>,
    /// A folder of its own, also writable. The caller deletes it. Windows
    /// replaces `TEMP` by one that it makes and deletes for each program.
    pub temporary: PathBuf,
    /// Existing folders it must not see, also inside a writable one. While it
    /// runs, neither they nor the folders above them can be renamed.
    pub hidden: Vec<PathBuf>,
    /// Whether it reaches the internet. Services of this computer stay closed.
    pub internet: bool,
    /// Its variables besides those of `environment`. They never appear in a
    /// command line.
    pub variables: BTreeMap<String, String>,
}
/// What to run.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum Program {
    /// A script for Windows PowerShell. The exit code is that of its last command.
    Script(String),
    /// A program by its full path, with its arguments. A batch file is refused,
    /// because `cmd` would read its arguments as commands.
    Direct {
        path: PathBuf,
        arguments: Vec<String>,
    },
}
impl Program {
    /// The program that people call `command`, found in the `PATH` it will get.
    pub fn named(command: &str, arguments: &[String]) -> io::Result<Self> {
        programs::named(command, arguments, &environment::path()?)
    }
    fn line(&self) -> io::Result<String> {
        match self {
            Self::Script(script) => powershell(script),
            Self::Direct { path, arguments } => {
                let program = path
                    .extension()
                    .is_some_and(|e| e.eq_ignore_ascii_case("exe"));
                if !program || !path.is_absolute() {
                    return Err(io::Error::other(format!(
                        "{} is no program that can be isolated.",
                        path.display()
                    )));
                }
                let mut line = format!("\"{}\"", starter::text(path)?);
                for argument in arguments {
                    line.push(' ');
                    line.push_str(&quoted(argument)?);
                }
                Ok(line)
            }
        }
    }
}
/// Where the program's error output goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Errors {
    /// Into standard output, in the order it was written.
    WithOutput,
    Apart,
}
/// What the starter is told, in a variable of its own process.
#[derive(Serialize, Deserialize)]
struct Order {
    program: Program,
    rules: Rules,
    errors: Errors,
}

/// Prepare `program` under `rules`. `starter` is the program that calls `serve`.
/// Its streams are those of the isolated program.
pub fn command(
    starter: &Path,
    program: Program,
    rules: &Rules,
    errors: Errors,
) -> io::Result<Command> {
    let line = program.line()?;
    let order = serde_json::to_string(&Order {
        program,
        rules: rules.clone(),
        errors,
    })?;
    if [&line, &order]
        .iter()
        .any(|text| text.encode_utf16().count() > LONGEST)
    {
        return Err(io::Error::other(
            "The command is too long for Windows. Save it as a script file and run that.",
        ));
    }
    let mut command = Command::new(starter);
    command.arg(starter::OUTER).env(starter::ORDER, order);
    Ok(command)
}
/// The starter's work, when this process was started as one: call it before
/// anything else and end the process with the code it returns.
pub fn serve() -> Option<i32> {
    starter::serve()
}
/// Whether this Windows can enforce such rules. Asked once.
pub fn offered() -> bool {
    static ANSWER: OnceLock<bool> = OnceLock::new();
    *ANSWER.get_or_init(|| {
        let folder = super::storage_root();
        let rules = Rules {
            directory: folder.clone(),
            writable: vec![folder.clone()],
            temporary: folder.clone(),
            hidden: vec![folder.join("Data")],
            internet: false,
            variables: BTreeMap::new(),
        };
        starter::request("cmd.exe".into(), &rules)
            .and_then(|request: ContainerRequest| {
                v1::probe(Some(&request)).map_err(|e| io::Error::other(e.to_string()))
            })
            .is_ok_and(|answer| answer.tier.is_some())
    })
}

/// The command line that runs `script` as one quoted argument. In the encoded
/// form PowerShell would write errors as XML. The exit code is that of the last
/// command: PowerShell itself would turn every code of a program into 1.
///
/// The execution policy is `Bypass`, because the isolation is what protects.
/// The modules of the everyday commands are loaded by their path, because without
/// an index (`index`) PowerShell would read every module to find the first one.
fn powershell(script: &str) -> io::Result<String> {
    const BEFORE: &str = "$ProgressPreference='SilentlyContinue'\n\
        try{[Console]::OutputEncoding=$OutputEncoding=[Text.UTF8Encoding]::new($false)}catch{}\n\
        foreach($m in 'Management','Utility'){Import-Module \"$PSHOME\\Modules\\Microsoft.PowerShell.$m\"}";
    const AFTER: &str = "if($?){exit 0}elseif($LASTEXITCODE){exit $LASTEXITCODE}else{exit 1}";
    Ok(format!(
        "\"{}\\WindowsPowerShell\\v1.0\\powershell.exe\" -NoLogo -NoProfile -NonInteractive \
         -ExecutionPolicy Bypass -Command {}",
        system_folder()?,
        quoted(&format!("{BEFORE}\n{script}\n{AFTER}"))?
    ))
}
/// `C:\Windows\System32`, from Windows itself and not from a variable.
fn system_folder() -> io::Result<String> {
    let mut name = [0u16; 260];
    // SAFETY: the buffer outlives the call, which returns the length it wrote.
    let length = unsafe { GetSystemDirectoryW(Some(&mut name)) } as usize;
    let name = name.get(..length).filter(|name| !name.is_empty());
    name.map(String::from_utf16_lossy)
        .ok_or_else(io::Error::last_os_error)
}
/// One argument, as Windows' C runtime and Rust take a command line apart.
fn quoted(argument: &str) -> io::Result<String> {
    if argument.contains('\0') {
        return Err(io::Error::other("An argument contains a zero character."));
    }
    let mut out = String::from("\"");
    let mut slashes = 0;
    for c in argument.chars() {
        match c {
            '\\' => slashes += 1,
            '"' => {
                // Backslashes count twice in front of a quote only.
                out.push_str(&"\\".repeat(slashes + 1));
                slashes = 0;
            }
            _ => slashes = 0,
        }
        out.push(c);
    }
    out.push_str(&"\\".repeat(slashes));
    out.push('"');
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arguments_arrive_as_they_were_given() {
        for (argument, line) in [
            ("plain", r#""plain""#),
            ("", r#""""#),
            ("two words", r#""two words""#),
            (r"C:\Program Files\", r#""C:\Program Files\\""#),
            (r#"say "hi""#, r#""say \"hi\"""#),
            (r#"a\"b"#, r#""a\\\"b""#),
            ("%PATH% & calc", r#""%PATH% & calc""#),
        ] {
            assert_eq!(quoted(argument).unwrap(), line);
        }
        assert!(quoted("a\0b").is_err());
    }
    #[test]
    fn only_programs_are_started_directly() {
        let line = |path: &str| {
            Program::Direct {
                path: path.into(),
                arguments: vec!["x y".into()],
            }
            .line()
        };
        assert_eq!(
            line(r"C:\a b\tool.EXE").unwrap(),
            r#""C:\a b\tool.EXE" "x y""#
        );
        for path in [r"C:\tool.cmd", r"C:\tool.bat", r"C:\tool", "tool.exe"] {
            assert!(line(path).is_err(), "{path}");
        }
    }
}
