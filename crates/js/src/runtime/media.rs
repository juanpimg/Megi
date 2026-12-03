//! `HTMLMediaElement`, `HTMLVideoElement`, `HTMLAudioElement`, and `HTMLSourceElement` (M6#6).

use std::sync::atomic::{AtomicBool, Ordering};

/// Whether the host has a process-isolated decoder for VP9/AV1/Opus/AAC.
static EXTERNAL_CODECS: AtomicBool = AtomicBool::new(false);

/// Declares the availability of the external media decoder for this process.
pub fn set_external_media_codecs(available: bool) {
    EXTERNAL_CODECS.store(available, Ordering::Relaxed);
}

pub(crate) fn external_media_codecs() -> bool {
    EXTERNAL_CODECS.load(Ordering::Relaxed)
}

pub(crate) mod audio;
pub(crate) mod audio_bridge;
mod bridge;
mod isobmff;
mod mse;
mod mse_store;
mod ops;
mod providers;
mod state;

pub(crate) use bridge::install_js;
pub use mse_store::{MseMediaStore, MseSourceData};
pub(crate) use ops::{MediaAction, MediaOps, can_play_type_mime};
pub use providers::{DecodedMediaView, MediaDecodeProvider, MediaFrameView};
pub use state::MediaMetadata;
pub(crate) use state::{MediaCommand, MediaSnapshot, MediaStore};
