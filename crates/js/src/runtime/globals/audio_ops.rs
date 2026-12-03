//! Installs the narrow `AudioOps` capability table used by the Web Audio bridge.
//!
//! Keeps `install.rs` small and mirrors `media_ops.rs`: the closures are non-capturing,
//! the audio clock is supplied by the host when available, and all decoding is pure Rust.

use boa_engine::Context;

use super::with_context_host;
use crate::error::JsError;
use crate::runtime::media::audio::{
    AudioOps, decode_wave_pcm, default_analyser_data, next_audio_id,
};
use crate::runtime::media::audio_bridge::install_audio_js;

/// Reads the host's monotonic clock in milliseconds and converts to seconds. Returns 0.0
/// when no host realm is attached (worker contexts).
fn audio_clock(context: &mut Context) -> f64 {
    with_context_host(context, |host| host.now_ms())
        .map(|ms| ms as f64 / 1000.0)
        .unwrap_or(0.0)
}

/// Registers a native allocation and returns a fresh id; the JS side keeps the samples.
fn audio_alloc(context: &mut Context, _channels: u32, _length: u32, _sample_rate: u32) -> u32 {
    let _ = context;
    next_audio_id()
}

pub(super) fn install_audio(context: &mut Context) -> Result<(), JsError> {
    AudioOps::install(
        context,
        AudioOps {
            current_time: audio_clock,
            alloc_buffer: audio_alloc,
            decode_wav: decode_wave_pcm,
            analyser_data: |id| default_analyser_data(id, 256),
        },
    );
    install_audio_js(context).map_err(JsError::Internal)
}
