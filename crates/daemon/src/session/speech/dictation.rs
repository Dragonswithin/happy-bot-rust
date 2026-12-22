//! On-device dictation setup, ported from the reference `dictation_setup.py`:
//! the CPU speech engine (`pywhispercpp==1.5.1` in its private environment,
//! unless `whisper-cli` is installed) and a pinned Whisper model.
//!
//! Models are `ggml-<size>.bin` in `features/whisper`, part of the relocatable
//! `speech` store, checked by size and SHA-256 (`packages::download`). An
//! existing engine or model of the right size is reused without contacting
//! the network; while Local Only is on, anything missing is refused instead
//! of downloaded. Blocking: callers run it on a blocking thread.
use super::{packages, transcribe};
use crate::session::api::{Fault, Result};
use std::path::PathBuf;

const MODELS: &[(&str, u64, &str)] = &[
    (
        "tiny",
        77691713,
        "be07e048e1e599ad46341c8d2a135645097a538221678b7acdd1b1919c6e1b21",
    ),
    (
        "base",
        147951465,
        "60ed5bc3dd14eea856493d334349b405782ddcaf0028d4b5df4088345fba2efe",
    ),
];

/// Install the CPU engine when missing and download a pinned Whisper model.
pub(super) fn prepare(size: &str, local_only: bool) -> Result<PathBuf> {
    let Some(&(name, bytes, digest)) = MODELS.iter().find(|m| m.0 == size) else {
        return Err(Fault::invalid("Choose Whisper Tiny or Base."));
    };
    let target = packages::folder()
        .join("whisper")
        .join(format!("ggml-{name}.bin"));
    if transcribe::local_speech_engine().is_none() {
        if local_only {
            return Err(Fault::denied(
                "Local only is on. Enable downloads to install the speech engine.",
            ));
        }
        packages::install(transcribe::PACKAGE, local_only)?;
    }
    if !target
        .metadata()
        .is_ok_and(|m| m.is_file() && m.len() == bytes)
    {
        if local_only {
            return Err(Fault::denied(
                "Local only is on. Choose a model file on this computer, or enable downloads.",
            ));
        }
        packages::download(
            &format!("https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-{name}.bin"),
            &target,
            bytes,
            digest,
            local_only,
        )?;
    }
    Ok(target)
}

#[cfg(test)]
mod tests {
    #[test]
    fn only_the_pinned_sizes() {
        let err = super::prepare("huge", false).unwrap_err();
        assert_eq!(err.message, "Choose Whisper Tiny or Base.");
        for (_, size, digest) in super::MODELS {
            assert!(*size > 50_000_000 && digest.len() == 64);
        }
    }
}
