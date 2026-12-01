//! Pure safe Rust free-codec media containers and decoders (M6#6).
//!
//! Supports:
//! - Video: WebM/Matroska EBML demuxing + VP8 keyframe pixel decoding (`V_VP8`)
//! - Audio: uncompressed RIFF/WAVE (`PCM`), native lossless `FLAC` (`fLaC` RFC 9639),
//!   and `Ogg` (`OpusHead` / `vorbis` identification + CRC-32 container timing)

pub mod audio;
mod flac;
pub mod webm;

use std::fmt;

pub use audio::{AudioCodec, AudioTrack};
pub use webm::{VideoCodec, VideoFrame, mux_webm_vp8};

/// Supported free media container formats.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MediaFormat {
    WebM,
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
    /// Returns the video frame active at `time_secs` (last frame with `pts_secs <= time_secs`).
    pub fn frame_at(&self, time_secs: f64) -> Option<&VideoFrame> {
        let t = time_secs.max(0.0);
        let mut selected = self.video_frames.first();
        for frame in &self.video_frames {
            if frame.pts_secs <= t {
                selected = Some(frame);
            } else {
                break;
            }
        }
        selected
    }
}

/// Sniffs free media container format by magic header bytes.
pub fn detect_media_format(bytes: &[u8]) -> MediaFormat {
    if bytes.starts_with(&[0x1A, 0x45, 0xDF, 0xA3]) {
        MediaFormat::WebM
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
/// WHATWG HTML §4.8.2: the return value is a confidence, not a capability report —
/// `"probably"` claims the resource *will* play, so it is only returned when every codec in
/// the type string has a real decoder here: VP8 keyframes to pixels, PCM/IEEE-float WAVE and
/// native FLAC to samples. The Ogg demuxer recovers container timing but has no Opus/Vorbis
/// PCM decoder and the WebM demuxer ignores audio tracks entirely (§4.8.11 media resources),
/// so those combinations answer `""` (cannot play) or `"maybe"` (partially: the video track
/// plays, the audio track stays silent) instead of promising sound that never comes.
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
    match essence {
        "video/webm" => {
            if codecs_val.is_empty() {
                return "maybe";
            }
            let mut video = false;
            let mut silent_audio = false;
            for token in codecs_val
                .split(',')
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                if token.eq_ignore_ascii_case("vp8") {
                    video = true;
                } else if token.eq_ignore_ascii_case("opus") || token.eq_ignore_ascii_case("vorbis")
                {
                    silent_audio = true;
                } else {
                    return "";
                }
            }
            match (video, silent_audio) {
                (true, false) => "probably",
                (true, true) => "maybe",
                (false, _) => "",
            }
        }
        // No WebM audio track is ever demuxed into samples.
        "audio/webm" => "",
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
        MediaFormat::WebM => {
            let webm = webm::decode_webm(bytes, limits)?;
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
        MediaFormat::Unknown => Err(MediaError::InvalidContainer("unrecognized media header")),
    }
}
