//! Play a short sound through the user's default output.
use windows::{
    Win32::Media::Audio::{PlaySoundW, SND_MEMORY, SND_NODEFAULT, SND_SYNC},
    core::PCWSTR,
};

/// Play a complete wave file and wait for its end. `false` without a usable
/// output. Blocks for the length of the sound.
pub fn play(wave: &[u8]) -> bool {
    // SAFETY: with `SND_MEMORY` the pointer is to a wave file in memory, which
    // stays valid because the call returns only when the sound has ended.
    unsafe {
        PlaySoundW(
            PCWSTR(wave.as_ptr().cast()),
            None,
            SND_MEMORY | SND_SYNC | SND_NODEFAULT,
        )
    }
    .as_bool()
}
