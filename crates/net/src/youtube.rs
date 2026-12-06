//! YouTube (Innertube) `player` response parsing and format resolution.
//!
//! Turns a video id into selectable media-format URLs without importing a
//! JavaScript engine: signature / `n`-parameter transforms are injected through
//! [`YtScriptEvaluator`], the same dependency-inversion used by `PacEvaluator`.
//! Parsing is pure and offline-testable; only [`resolve_player`] touches the net.

mod browse;
mod error;
mod parse;
mod resolve;
mod types;
mod url;

pub use browse::{
    YtChannelPage, YtVideoCard, YtWatchMeta, extract_initial_data_from_html, parse_channel_page,
    parse_video_cards, parse_watch_meta,
};
pub use error::{YoutubeError, YtScriptEvaluator, set_yt_script_evaluator, yt_script_evaluator};
pub use parse::{
    PlayerResponse, extract_player_response_from_html, parse_player_response, parse_video_id,
};
pub use resolve::{
    resolve_channel, resolve_home_feed, resolve_player, resolve_player_best, resolve_search,
    resolve_watch_next,
};
pub use types::{
    ByteRangeSpec, Format, FormatPreference, QualityStream, SignatureCipher, VideoDetails,
    YtClientProfile,
};
pub use url::{YoutubeRoute, is_youtube_host, parse_start_seconds, parse_youtube_route};

#[cfg(test)]
mod tests;
