//! Pure safe Rust free-codec media containers and decoders (M6#6).
//!
//! Supports:
//! - Video: WebM/Matroska EBML demuxing + VP8 keyframe pixel decoding (`V_VP8`)
//! - Audio: uncompressed RIFF/WAVE (`PCM`), native lossless `FLAC` (`fLaC` RFC 9639),
//!   and `Ogg` (`OpusHead` / `vorbis` identification + CRC-32 container timing)

pub mod audio;
pub mod external;
mod flac;
pub mod fmp4;
pub mod stream;
pub mod stream_player;
pub mod webm;

use std::fmt;

pub use audio::{AudioCodec, AudioTrack};
pub use stream_player::{
    StreamAudioChunk, StreamMediaConfig, StreamMediaSession, StreamVideoFrame,
};
pub use webm::{VideoCodec, VideoFrame, mux_webm_vp8};

/// Supported free media container formats.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MediaFormat {
    WebM,
    Mp4,
    Wav,
    Flac,
    Ogg,
    Unknown,
}

/// Typed errors returned while demuxing or decoding media containers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MediaError {
    InvalidContainer(&'static str),
    Truncated(&'static str),
    UnsupportedCodec(&'static str),
    LimitExceeded {
        what: &'static str,
        limit: u64,
        actual: u64,
    },
}

impl fmt::Display for MediaError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidContainer(msg) => write!(f, "invalid media container: {msg}"),
            Self::Truncated(ctx) => write!(f, "truncated media data: {ctx}"),
            Self::UnsupportedCodec(msg) => write!(f, "unsupported media codec: {msg}"),
            Self::LimitExceeded {
                what,
                limit,
                actual,
            } => write!(f, "media limit exceeded for {what}: {actual} > {limit}"),
        }
    }
}

impl std::error::Error for MediaError {}

/// Anti-DoS caps applied by [`decode_media`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MediaLimits {
    pub max_input_bytes: usize,
    pub max_video_frames: usize,
    pub max_audio_samples: usize,
    pub max_dimension: u32,
    pub max_pixels: u64,
}

impl Default for MediaLimits {
    fn default() -> Self {
        Self {
            max_input_bytes: 32 * 1024 * 1024,
            max_video_frames: 64,
            max_audio_samples: 4 * 1024 * 1024,
            max_dimension: 4096,
            max_pixels: 16 * 1024 * 1024,
        }
    }
}

/// Decoded video keyframes and/or audio metadata + samples from a media resource.
#[derive(Clone, Debug, PartialEq)]
pub struct DecodedMedia {
    pub format: MediaFormat,
    pub duration_secs: f64,
    pub video_codec: Option<VideoCodec>,
    pub video_width: u32,
    pub video_height: u32,
    pub video_frames: Vec<VideoFrame>,
    pub audio: Option<AudioTrack>,
}

impl DecodedMedia {
    /// Returns the video frame active at `time_secs`: the latest frame whose `pts_secs` is at or
    /// before `time_secs`, or the earliest frame before the first one.
    ///
    /// Matroska stores frames in decode order (RFC 9559 §10: "Frames using references SHOULD be
    /// stored in coding order … timestamps might not be consecutive"), so `video_frames` is not
    /// sorted by presentation time and a single forward scan must not stop at the first later
    /// timestamp: that would return a frame from the future.
    pub fn frame_at(&self, time_secs: f64) -> Option<&VideoFrame> {
        let t = time_secs.max(0.0);
        let mut selected: Option<&VideoFrame> = None;
        for frame in &self.video_frames {
            let closer = selected.is_none_or(|best| frame.pts_secs >= best.pts_secs);
            if frame.pts_secs <= t && closer {
                selected = Some(frame);
            }
        }
        selected.or_else(|| {
            self.video_frames
                .iter()
                .min_by(|a, b| a.pts_secs.total_cmp(&b.pts_secs))
        })
    }
}

/// Sniffs free media container format by magic header bytes.
pub fn detect_media_format(bytes: &[u8]) -> MediaFormat {
    if bytes.starts_with(&[0x1A, 0x45, 0xDF, 0xA3]) {
        MediaFormat::WebM
    } else if bytes.len() >= 12 && &bytes[4..8] == b"ftyp" {
        let brand = &bytes[8..12];
        if matches!(
            brand,
            b"isom" | b"iso2" | b"iso5" | b"iso6" | b"dash" | b"mp41" | b"mp42" | b"avc1"
        ) {
            MediaFormat::Mp4
        } else {
            MediaFormat::Unknown
        }
    } else if bytes.len() >= 12 && &bytes[..4] == b"RIFF" && &bytes[8..12] == b"WAVE" {
        MediaFormat::Wav
    } else if bytes.starts_with(b"fLaC") {
        MediaFormat::Flac
    } else if bytes.starts_with(b"OggS") {
        MediaFormat::Ogg
    } else {
        MediaFormat::Unknown
    }
}

/// WHATWG HTML `HTMLMediaElement.canPlayType()` classifier for supported free codecs.
///
/// WHATWG HTML §4.8.2: the return value is a confidence, not a capability report — `"probably"`
/// claims the resource *will* play, and §4.8.11 defines a media resource as the whole thing the
/// type string names, audio track included. The accepted `codecs` values are exactly the codecs
/// this crate decodes:
///
/// - `vp8` and `vp8.<profile>` (RFC 6381 §3.3 profile suffix; the VP8 bitstream decoder does not
///   inspect the profile digits, so both spellings are the same decode path),
/// - for the audio-only types below, WAVE PCM/IEEE-float and native FLAC to samples.
///
/// Every other codec — `vp9`, `av01.*`, `avc1.*`, `opus`, `vorbis`, … — answers `""` (not
/// supported), alone or anywhere in a `codecs` list. `"maybe"` is reserved for a `video/webm`
/// with no `codecs` parameter, where the confidence genuinely cannot be raised. The Ogg demuxer
/// recovers container timing only and the WebM demuxer ignores audio tracks entirely, so
/// neither can back a `"probably"`.
pub fn can_play_type(mime: &str) -> &'static str {
    let trimmed = mime.trim().to_ascii_lowercase();
    let (essence, params) = match trimmed.split_once(';') {
        Some((e, p)) => (e.trim(), p),
        None => (trimmed.as_str(), ""),
    };
    let codecs_val = params
        .split(';')
        .find_map(|part| {
            let (k, v) = part.trim().split_once('=')?;
            k.trim()
                .eq_ignore_ascii_case("codecs")
                .then(|| v.trim().trim_matches(['"', '\'']))
        })
        .unwrap_or("");
    let external = external::available();
    let tokens: Vec<&str> = codecs_val
        .split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .collect();
    match essence {
        "video/webm" => {
            if tokens.is_empty() {
                return "maybe";
            }
            let mut video = false;
            for token in tokens {
                // RFC 6381 §3.3: `vp8.0` names the same codec with an explicit profile.
                let base = token.split('.').next().unwrap_or(token);
                match base.to_ascii_lowercase().as_str() {
                    "vp8" => video = true,
                    "vp9" | "vp09" | "av01" | "opus" | "vorbis" if external => {
                        video |= base != "opus" && base != "vorbis"
                    }
                    _ => return "",
                }
            }
            if video { "probably" } else { "" }
        }
        "audio/webm" => {
            if external
                && !tokens.is_empty()
                && tokens
                    .iter()
                    .all(|token| matches!(token.to_ascii_lowercase().as_str(), "opus" | "vorbis"))
            {
                "probably"
            } else {
                ""
            }
        }
        "video/mp4" | "audio/mp4" => {
            if external
                && !tokens.is_empty()
                && tokens.iter().all(|token| {
                    matches!(
                        token
                            .split('.')
                            .next()
                            .unwrap_or(token)
                            .to_ascii_lowercase()
                            .as_str(),
                        "avc1"
                            | "avc3"
                            | "hvc1"
                            | "hev1"
                            | "vp09"
                            | "av01"
                            | "mp4a"
                            | "opus"
                            | "flac"
                    )
                })
            {
                "probably"
            } else {
                ""
            }
        }
        "audio/wav" | "audio/x-wav" | "audio/wave" | "audio/flac" | "audio/x-flac" => "probably",
        // The Ogg demuxer parses OpusHead/Vorbis headers for timing only; it never produces PCM.
        "audio/ogg" | "application/ogg" => "",
        _ => "",
    }
}

/// Decodes a media resource using pure safe Rust free-codec decoders and `limits`.
pub fn decode_media(bytes: &[u8], limits: &MediaLimits) -> Result<DecodedMedia, MediaError> {
    if bytes.len() > limits.max_input_bytes {
        return Err(MediaError::LimitExceeded {
            what: "media input bytes",
            limit: limits.max_input_bytes as u64,
            actual: bytes.len() as u64,
        });
    }
    match detect_media_format(bytes) {
        MediaFormat::Wav => {
            let track = audio::decode_wav(bytes, limits)?;
            Ok(DecodedMedia {
                format: MediaFormat::Wav,
                duration_secs: track.duration_secs,
                video_codec: None,
                video_width: 0,
                video_height: 0,
                video_frames: Vec::new(),
                audio: Some(track),
            })
        }
        MediaFormat::Flac => {
            let track = flac::decode_flac(bytes, limits)?;
            Ok(DecodedMedia {
                format: MediaFormat::Flac,
                duration_secs: track.duration_secs,
                video_codec: None,
                video_width: 0,
                video_height: 0,
                video_frames: Vec::new(),
                audio: Some(track),
            })
        }
        MediaFormat::Ogg => {
            let track = audio::decode_ogg(bytes, limits)?;
            Ok(DecodedMedia {
                format: MediaFormat::Ogg,
                duration_secs: track.duration_secs,
                video_codec: None,
                video_width: 0,
                video_height: 0,
                video_frames: Vec::new(),
                audio: Some(track),
            })
        }
        MediaFormat::WebM => match webm::decode_webm(bytes, limits) {
            Ok(webm) => {
                if (webm.frames.is_empty() || webm.has_audio)
                    && external::available()
                    && let Ok(decoded) =
                        external::decode_with_ffmpeg(bytes, limits, MediaFormat::WebM)
                {
                    return Ok(decoded);
                }
                Ok(DecodedMedia {
                    format: MediaFormat::WebM,
                    duration_secs: webm.duration_secs,
                    video_codec: webm.codec,
                    video_width: webm.width,
                    video_height: webm.height,
                    video_frames: webm.frames,
                    audio: webm.audio,
                })
            }
            Err(err) => {
                if external::available()
                    && let Ok(decoded) =
                        external::decode_with_ffmpeg(bytes, limits, MediaFormat::WebM)
                {
                    return Ok(decoded);
                }
                Err(err)
            }
        },
        MediaFormat::Mp4 => external::decode_with_ffmpeg(bytes, limits, MediaFormat::Mp4),
        MediaFormat::Unknown => Err(MediaError::InvalidContainer("unrecognized media header")),
    }
}
