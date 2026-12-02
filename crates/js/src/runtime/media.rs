//! `HTMLMediaElement`, `HTMLVideoElement`, `HTMLAudioElement`, and `HTMLSourceElement` (M6#6).

mod bridge;
mod mse;
mod ops;
mod state;

pub(crate) use bridge::install_js;
pub(crate) use ops::{MediaAction, MediaOps, can_play_type_mime};
pub use state::MediaMetadata;
pub(crate) use state::{MediaCommand, MediaSnapshot, MediaStore};
