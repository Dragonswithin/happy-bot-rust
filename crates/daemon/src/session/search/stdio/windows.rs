//! A tool program on Windows, in the isolation of the assistant's commands.
//!
//! `tools::sandbox::program` decides what it may do: read the drives of this
//! computer without Happy Bot's own folders, change only a temporary folder, and
//! reach the internet unless Local Only is on. It reaches no other service of
//! this computer. Its variables travel in the starter's own environment, never
//! in a command line. Where Windows cannot protect it, it does not start.
use super::{
    super::{Outcome, Problem},
    FAILED, Running,
};
use crate::session::{
    process,
    tools::sandbox::{self, Temporary},
};
use happy_bot_core::search::Source;
use happy_bot_platform::process::Tree;
use std::process::Stdio;

const MISSING: Problem = Problem::new(
    "unavailable",
    "This tool program cannot run here. Enter the name or full path of an installed program (.exe) or of a program installed with npm.",
);
const UNPROTECTED: Problem = Problem::new(
    "unavailable",
    "This Windows cannot protect tool programs. Install the latest Windows updates, or use a tool server with a web address.",
);
/// Dropped in this order: a running program would hold its folder open.
pub(super) type Kept = (Tree, Temporary);

/// Start the program of `source` with its input and output connected.
pub(super) async fn start(source: &Source<'_>) -> Outcome<Running> {
    let local_only = source.local_only;
    let server = source.server.clone();
    let (mut command, temporary) =
        super::super::bounded(&super::super::READS, super::super::LIMIT, move || {
            if !sandbox::offered() {
                return Err(UNPROTECTED);
            }
            sandbox::program(&server.command, &server.args, &server.env, local_only)
                .map_err(|_| MISSING)
        })
        .await
        .map_err(|_| super::super::TIMEOUT)??;
    command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    let (child, tree) = process::start(&mut command).map_err(|_| FAILED)?;
    Ok(Running {
        child,
        _kept: (tree, temporary),
    })
}
