//! Which program a configured command line means on Windows.
//!
//! People name a tool program as its instructions do: `npx`, `uvx`,
//! `C:\Tools\notes.exe` or `cmd /c npx`. `named` turns that into the full path of
//! an executable file and its arguments, or says why it cannot. It looks in the
//! `PATH` the isolated program will get, never in the current folder, and never
//! at a path on another computer.
//!
//! A batch file is not started, because `cmd` would read the arguments as
//! commands. Those that npm writes only start Node with a script, so `script`
//! reads which one and `named` starts Node itself.
use super::Program;
use happy_bot_core::paths::is_local;
use std::{
    fs, io,
    path::{Path, PathBuf},
};

/// npm's own files are far smaller.
const LONGEST_BATCH: u64 = 16 * 1024;

/// The program that `command` with `arguments` starts, given the `PATH`.
pub(super) fn named(command: &str, arguments: &[String], path: &str) -> io::Result<Program> {
    let (command, arguments) = without_cmd(command.trim(), arguments);
    let file = found(command, path)?;
    if has_extension(&file, &["exe"]) {
        return Ok(Program::Direct {
            path: file,
            arguments: arguments.to_vec(),
        });
    }
    let folder = file.parent().unwrap_or(Path::new(""));
    let script = fs::metadata(&file)
        .is_ok_and(|about| about.len() <= LONGEST_BATCH)
        .then(|| fs::read_to_string(&file).ok())
        .flatten()
        .and_then(|text| script(&text, folder))
        .filter(|script| script.is_file())
        .ok_or_else(|| {
            io::Error::other(format!(
                "{} is a batch file, which cannot be protected. Enter the program that it starts.",
                file.display()
            ))
        })?;
    let beside = folder.join("node.exe");
    let node = if beside.is_file() {
        beside
    } else {
        found("node.exe", path)?
    };
    let mut all = vec![super::starter::text(&script)?];
    all.extend_from_slice(arguments);
    Ok(Program::Direct {
        path: node,
        arguments: all,
    })
}
/// Many instructions start a program through `cmd /c`, which adds nothing here.
fn without_cmd<'a>(command: &'a str, arguments: &'a [String]) -> (&'a str, &'a [String]) {
    let is_cmd = ["cmd", "cmd.exe"]
        .iter()
        .any(|name| name.eq_ignore_ascii_case(command));
    match arguments {
        [option, inner, rest @ ..] if is_cmd && option.eq_ignore_ascii_case("/c") => {
            (inner.trim(), rest)
        }
        _ => (command, arguments),
    }
}
fn has_extension(file: &Path, wanted: &[&str]) -> bool {
    file.extension()
        .is_some_and(|e| wanted.iter().any(|w| e.eq_ignore_ascii_case(w)))
}
fn found(command: &str, path: &str) -> io::Result<PathBuf> {
    let missing = || io::Error::other(format!("The program {command} was not found."));
    let given = Path::new(command);
    let names: Vec<String> = if has_extension(given, &["exe", "cmd", "bat"]) {
        vec![command.to_owned()]
    } else {
        ["exe", "cmd", "bat"]
            .map(|extension| format!("{command}.{extension}"))
            .to_vec()
    };
    if given.is_absolute() && is_local(given) {
        return names
            .into_iter()
            .map(PathBuf::from)
            .find(|file| file.is_file())
            .ok_or_else(missing);
    }
    if command.is_empty() || command.contains(['\\', '/', ':', '"']) {
        return Err(io::Error::other(format!(
            "Enter the name or the full path of a program on this computer, not {command}."
        )));
    }
    // The aliases of the Microsoft Store are no files and are passed over.
    path.split(';')
        .map(|folder| Path::new(folder.trim().trim_matches('"')))
        .filter(|folder| folder.is_absolute() && is_local(folder))
        .flat_map(|folder| names.iter().map(|name| folder.join(name)))
        .find(|file| file.is_file())
        .ok_or_else(missing)
}
/// The script that a batch file of npm in `folder` gives to Node: the last one it
/// names below its own folder. The files that come with Node name it in a
/// variable, those of installed packages in the line that starts Node.
fn script(batch: &str, folder: &Path) -> Option<PathBuf> {
    if !batch.contains("%*") || !batch.to_ascii_lowercase().contains("node") {
        return None;
    }
    let below = batch.split('"').rev().find_map(|part| {
        // `SET "NPX_CLI_JS=%~dp0\node_modules\npm\bin\npx-cli.js"`
        let value = part.rsplit('=').next()?;
        let rest = value
            .strip_prefix("%dp0%\\")
            .or_else(|| value.strip_prefix("%~dp0\\"))?;
        has_extension(Path::new(rest), &["js", "cjs", "mjs"]).then_some(rest)
    })?;
    (!below.contains('%')).then(|| folder.join(below))
}

#[cfg(test)]
mod tests {
    use super::*;

    const OF_A_PACKAGE: &str = "@ECHO off\r\nGOTO start\r\n:find_dp0\r\nSET dp0=%~dp0\r\nEXIT /b\r\n:start\r\nSETLOCAL\r\nCALL :find_dp0\r\n\r\nIF EXIST \"%dp0%\\node.exe\" (\r\n  SET \"_prog=%dp0%\\node.exe\"\r\n) ELSE (\r\n  SET \"_prog=node\"\r\n  SET PATHEXT=%PATHEXT:;.JS;=;%\r\n)\r\n\r\nendLocal & goto #_undefined_# 2>NUL || title %COMSPEC% & \"%_prog%\"  \"%dp0%\\node_modules\\notes\\dist\\index.js\" %*\r\n";
    const OF_NODE: &str = ":: Created by npm, please don't edit manually.\r\n@ECHO OFF\r\nSETLOCAL\r\nSET \"NODE_EXE=%~dp0\\node.exe\"\r\nSET \"NPM_PREFIX_JS=%~dp0\\node_modules\\npm\\bin\\npm-prefix.js\"\r\nSET \"NPX_CLI_JS=%~dp0\\node_modules\\npm\\bin\\npx-cli.js\"\r\nFOR /F \"delims=\" %%F IN ('CALL \"%NODE_EXE%\" \"%NPM_PREFIX_JS%\"') DO (\r\n  SET \"NPM_PREFIX_NPX_CLI_JS=%%F\\node_modules\\npm\\bin\\npx-cli.js\"\r\n)\r\n\"%NODE_EXE%\" \"%NPX_CLI_JS%\" %*\r\n";

    fn all(program: Program) -> (PathBuf, Vec<String>) {
        match program {
            Program::Direct { path, arguments } => (path, arguments),
            Program::Script(script) => panic!("{script}"),
        }
    }
    #[test]
    fn a_batch_file_of_npm_names_its_script() {
        let folder = Path::new("C:\\npm");
        assert_eq!(
            script(OF_A_PACKAGE, folder),
            Some(folder.join("node_modules\\notes\\dist\\index.js"))
        );
        assert_eq!(
            script(OF_NODE, folder),
            Some(folder.join("node_modules\\npm\\bin\\npx-cli.js"))
        );
        for other in [
            "@echo off\r\necho %*\r\n",
            "node \"%dp0%\\tool.py\" %*",
            "node \"C:\\other\\tool.js\" %*",
            "node \"%dp0%\\%NAME%\\tool.js\" %*",
        ] {
            assert_eq!(script(other, folder), None, "{other}");
        }
    }
    #[test]
    fn a_name_is_looked_up_in_the_path_only() {
        let root = tempfile::tempdir().unwrap();
        let folder = |name: &str| {
            let folder = root.path().join(name);
            fs::create_dir_all(&folder).unwrap();
            folder
        };
        let (npm, tools) = (folder("npm"), folder("tools"));
        for file in ["node.exe", "uvx.exe", "plain.bat"] {
            fs::write(tools.join(file), "").unwrap();
        }
        fs::write(npm.join("notes.cmd"), OF_A_PACKAGE).unwrap();
        let script = npm.join("node_modules\\notes\\dist\\index.js");
        let path = format!("tools;{};\"{}\"", npm.display(), tools.display());
        let words = |words: &[&str]| words.iter().map(|w| w.to_string()).collect::<Vec<_>>();

        let direct = all(named("uvx", &words(&["a b", "&"]), &path).unwrap());
        assert_eq!(direct, (tools.join("uvx.exe"), words(&["a b", "&"])));
        // A package whose script is gone is not started in another way.
        assert!(named("notes", &[], &path).is_err());
        fs::create_dir_all(script.parent().unwrap()).unwrap();
        fs::write(&script, "").unwrap();
        let expected = (
            tools.join("node.exe"),
            words(&[script.to_str().unwrap(), "--x"]),
        );
        assert_eq!(
            all(named("notes", &words(&["--x"]), &path).unwrap()),
            expected
        );
        let through = named("cmd", &words(&["/c", "notes", "--x"]), &path).unwrap();
        assert_eq!(all(through), expected);
        let whole = tools.join("uvx");
        let full = all(named(whole.to_str().unwrap(), &[], "").unwrap());
        assert_eq!(full.0, tools.join("uvx.exe"));

        for refused in [
            "",
            "plain",
            "absent",
            ".\\uvx.exe",
            "tools\\uvx.exe",
            "\\\\server\\share\\uvx.exe",
            "C:uvx.exe",
        ] {
            assert!(named(refused, &[], &path).is_err(), "{refused}");
        }
    }
}
