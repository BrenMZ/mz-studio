//! MZ Studio core utilities: deterministic timeline timing, preview state and PCM.
use std::{error::Error, fmt};
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EnvelopeError(pub &'static str);
impl fmt::Display for EnvelopeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.0)
    }
}
impl Error for EnvelopeError {}
pub mod audio_mix;
pub mod color_scopes;
pub mod music_clock;
pub mod preview_cache;
pub mod preview_transport;
