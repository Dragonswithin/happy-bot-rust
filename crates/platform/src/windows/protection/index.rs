//! PowerShell's index of the installed modules, lent to isolated programs.
//!
//! PowerShell finds the module of a command, and also learns that a command does
//! not exist, by reading every module of the computer. That takes up to half a
//! minute, unless it finds an index from an earlier search. It cannot save one
//! from the isolation. So `MAKE` runs once in the isolation, the caller keeps
//! what `made` returns, and `lend` gives each program a copy in its temporary
//! folder. What a program does to its copy ends with it.
//!
//! The index only names commands of modules that PowerShell finds itself, and
//! `environment` limits those to the ones of Windows. A changed module is read
//! again, so an old index is slower but not wrong.
use super::Rules;
use std::{
    fs,
    io::{self, Read},
    path::{Path, PathBuf},
};

const VARIABLE: &str = "PSModuleAnalysisCachePath";
/// About 700 KB with the modules of Windows 11.
const LONGEST: u64 = 16 * 1024 * 1024;
/// How PowerShell begins the file.
const MARK: &[u8] = b"PSMODULECACHE";

/// The script that makes an index in the temporary folder of its rules. It needs
/// `lend` like every other program, and a few minutes at most. PowerShell writes
/// the file some seconds after the last module.
pub const MAKE: &str = "Get-Command | Out-Null\n\
    for ($i = 0; $i -lt 60 -and -not (Test-Path $env:PSModuleAnalysisCachePath); $i++) { Start-Sleep 1 }\n\
    Start-Sleep 3";

fn place(temporary: &Path) -> PathBuf {
    temporary.join("happy-bot-modules")
}
/// Let the program under `rules` use a copy of the index `saved`, if there is one.
pub fn lend(saved: &Path, rules: &mut Rules) -> io::Result<()> {
    let own = place(&rules.temporary);
    match fs::copy(saved, &own) {
        Ok(_) => {}
        Err(e) if e.kind() == io::ErrorKind::NotFound => {}
        Err(e) => return Err(e),
    }
    rules
        .variables
        .insert(VARIABLE.into(), super::starter::text(&own)?);
    Ok(())
}
/// The index that `MAKE` left in `temporary`.
pub fn made(temporary: &Path) -> io::Result<Vec<u8>> {
    let mut index = Vec::new();
    fs::File::open(place(temporary))?
        .take(LONGEST + 1)
        .read_to_end(&mut index)?;
    if index.len() as u64 > LONGEST || !index.starts_with(MARK) {
        return Err(io::Error::other("PowerShell made no index of its modules."));
    }
    Ok(index)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_program_gets_a_copy_and_only_an_index_is_kept() {
        let root = tempfile::tempdir().unwrap();
        let temporary = root.path().join("temporary");
        fs::create_dir(&temporary).unwrap();
        let mut rules = Rules {
            directory: root.path().into(),
            writable: vec![],
            temporary: temporary.clone(),
            hidden: vec![],
            internet: false,
            variables: Default::default(),
        };
        let saved = root.path().join("saved");
        lend(&saved, &mut rules).unwrap();
        let own = PathBuf::from(&rules.variables[VARIABLE]);
        assert!(own.starts_with(&temporary) && !own.exists());
        assert!(made(&temporary).is_err());

        fs::write(&saved, [MARK, b" one"].concat()).unwrap();
        lend(&saved, &mut rules).unwrap();
        assert_eq!(made(&temporary).unwrap(), fs::read(&saved).unwrap());
        fs::write(&own, "something else").unwrap();
        assert!(made(&temporary).is_err());
        assert!(fs::read(&saved).unwrap().starts_with(MARK));
    }
}
