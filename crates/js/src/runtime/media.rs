use std::sync::atomic::{AtomicBool, Ordering};

/// Whether the host has a process-isolated decoder for VP9/AV1/Opus/AAC.
static EXTERNAL_CODECS: AtomicBool = AtomicBool::new(false);

pub fn set_external_media_codecs(available: bool) {
    EXTERNAL_CODECS.store(available, Ordering::Relaxed);
}

pub(crate) fn external_media_codecs() -> bool {
    EXTERNAL_CODECS.load(Ordering::Relaxed)
}

mod bridge;
mod mse;
mod ops;
mod state;

pub(crate) use bridge::install_js;
pub(crate) use ops::{MediaAction, MediaOps, can_play_type_mime};
pub use state::MediaMetadata;
pub(crate) use state::{MediaCommand, MediaSnapshot, MediaStore};
