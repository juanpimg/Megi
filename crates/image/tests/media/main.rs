//! Integration tests for the pure-Rust media containers and decoders.
//!
//! The nine modules below share one integration target so that `crates/image/tests/`
//! stays within the `wide-directory` budget of the architecture gate. Cargo does not
//! autodiscover `tests/<directory>/main.rs`, so the target is declared in
//! `crates/image/Cargo.toml` as `[[test]] name = "media"`.
//!
//! `tests/common/mod.rs` is included once, here, instead of once per module: the
//! hand-built EBML/WebM builders live in a single module that every test module imports
//! through `crate::common`.

#[path = "../common/mod.rs"]
mod common;

mod media_budget_tests;
mod media_can_play_type_tests;
mod media_codec_honesty_tests;
mod media_flac_tests;
mod media_frame_at_tests;
mod media_tests;
mod stream_player_tests;
mod webm_block_tests;
mod webm_lacing_tests;
mod webm_track_vint_tests;
mod webm_truncation_tests;
