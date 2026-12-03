//! YouTube (Innertube) `player` response parsing and format resolution.
//!
//! Turns a video id into selectable media-format URLs without importing a
//! JavaScript engine: signature / `n`-parameter transforms are injected through
//! [`YtScriptEvaluator`], the same dependency-inversion used by `PacEvaluator`.
//! Parsing is pure and offline-testable; only [`resolve_player`] touches the net.

mod error;
mod parse;
mod resolve;
mod types;

pub use error::{YoutubeError, YtScriptEvaluator, set_yt_script_evaluator, yt_script_evaluator};
pub use parse::{
    PlayerResponse, extract_player_response_from_html, parse_player_response, parse_video_id,
};
pub use resolve::resolve_player;
pub use types::{
    ByteRangeSpec, Format, FormatPreference, SignatureCipher, VideoDetails, YtClientProfile,
};

#[cfg(test)]
mod tests;
