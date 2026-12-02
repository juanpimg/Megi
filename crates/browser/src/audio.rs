//! OS PCM audio output sinks and A/V master clock synchronization (`YT-3`).

pub mod clock;
pub mod sink;
#[cfg(test)]
mod tests;

pub use clock::{AvMasterClock, FrameSyncAction};
pub use sink::{
    AudioBackendKind, AudioError, AudioSink, AudioSpec, MemoryAudioSink, SystemAudioSink,
    f32_samples_to_s16le,
};
