//! Shared requirements for commands and office installs in a visible terminal.
use super::{
    api::{Fault, Result},
    platform,
};

/// Report a missing dependency before prompting or starting a job. Without
/// the recorder the shell can only return status 127 and an empty transcript.
pub(super) fn check_helpers() -> Result<()> {
    for (binary, description) in [
        ("bash", "Bash"),
        ("script", "the util-linux script program"),
    ] {
        if platform::files::program(binary).is_none() {
            return Err(Fault::new(
                "unavailable",
                format!(
                    "Happy Bot needs {description} to run commands in a terminal. No command ran."
                ),
            ));
        }
    }
    Ok(())
}
