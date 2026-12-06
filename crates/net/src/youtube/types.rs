//! Owned data types for Innertube client profiles and media formats.

use serde::Deserialize;

use super::error::{YoutubeError, YtScriptEvaluator, yt_script_evaluator};

/// Innertube client to impersonate in `context.client` (versions from yt-dlp).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum YtClientProfile {
    Android,
    Ios,
    WebEmbedded,
    Visionos,
    Tv,
}

impl YtClientProfile {
    /// Value of the `clientName` field.
    pub const fn client_name(self) -> &'static str {
        match self {
            Self::Android => "ANDROID",
            Self::Ios => "IOS",
            Self::WebEmbedded => "WEB_EMBEDDED_PLAYER",
            Self::Visionos => "VISIONOS",
            Self::Tv => "TVHTML5",
        }
    }

    /// Value of the `clientVersion` field.
    pub const fn client_version(self) -> &'static str {
        match self {
            Self::Android => "21.26.364",
            Self::Ios => "21.26.4",
            Self::WebEmbedded => "2.20260708.00.00",
            Self::Visionos => "1.02",
            Self::Tv => "7.20260707.07.00",
        }
    }

    /// Numeric id sent in `X-YouTube-Client-Name`.
    pub const fn client_id(self) -> u32 {
        match self {
            Self::Android => 3,
            Self::Ios => 5,
            Self::WebEmbedded => 56,
            Self::Visionos => 101,
            Self::Tv => 7,
        }
    }

    /// Client-appropriate `User-Agent`.
    pub const fn user_agent(self) -> &'static str {
        match self {
            Self::Android => "com.google.android.youtube/21.26.364 (Linux; U; Android 11) gzip",
            Self::Ios => {
                "com.google.ios.youtube/21.26.4 (iPhone16,2; U; CPU iOS 18_3_2 like Mac OS X;)"
            }
            Self::WebEmbedded => {
                "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/18.3.1 Safari/605.1.15"
            }
            Self::Visionos => {
                "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/18.3 Safari/605.1.15"
            }
            Self::Tv => {
                "Mozilla/5.0 (SMART-TV; LINUX; Tizen 6.0) AppleWebKit/537.36 (KHTML, like Gecko) Version/6.0 TV Safari/537.36"
            }
        }
    }

    /// `true` for clients whose `signatureCipher` needs the player JS runtime.
    pub const fn requires_js_player(self) -> bool {
        !matches!(self, Self::Android | Self::Ios | Self::Visionos)
    }
}

/// `videoDetails` identity metadata.
#[derive(Clone, Debug, Default, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct VideoDetails {
    #[serde(default)]
    pub video_id: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub author: String,
    #[serde(default, deserialize_with = "de_num_string")]
    pub length_seconds: u64,
    #[serde(default)]
    pub short_description: String,
    #[serde(default)]
    pub view_count: String,
    #[serde(default)]
    pub channel_id: String,
    #[serde(default)]
    pub is_live_content: bool,
}

/// Inclusive byte span from `initRange` / `indexRange`.
#[derive(Clone, Debug, Default, Deserialize, PartialEq, Eq)]
pub struct ByteRangeSpec {
    #[serde(default, deserialize_with = "de_num_string")]
    pub start: u64,
    #[serde(default, deserialize_with = "de_num_string")]
    pub end: u64,
}

impl ByteRangeSpec {
    /// Converts to the DASH crate's inclusive byte span type.
    pub const fn span(&self) -> crate::dash::ByteSpan {
        crate::dash::ByteSpan {
            start: self.start,
            end: self.end,
        }
    }
}

/// Deserializes a JSON number or a numeric string into `u64` (Innertube mixes both).
fn de_num_string<'de, D>(d: D) -> Result<u64, D::Error>
where
    D: serde::Deserializer<'de>,
{
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum NumOrStr {
        Num(u64),
        Str(String),
    }
    Ok(match NumOrStr::deserialize(d)? {
        NumOrStr::Num(n) => n,
        NumOrStr::Str(s) => s.parse().unwrap_or(0),
    })
}

/// One downloadable media format from `formats` or `adaptiveFormats`.
#[derive(Clone, Debug, Default, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Format {
    #[serde(default)]
    pub itag: u32,
    #[serde(default)]
    pub mime_type: String,
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub fps: Option<u32>,
    #[serde(default, deserialize_with = "de_num_string")]
    pub bitrate: u64,
    #[serde(default)]
    pub quality_label: String,
    pub url: Option<String>,
    pub signature_cipher: Option<String>,
    pub init_range: Option<ByteRangeSpec>,
    pub index_range: Option<ByteRangeSpec>,
}

/// Selectable resolved playback stream option paired with optional adaptive audio.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct QualityStream {
    pub label: String,
    pub height: u32,
    pub fps: u32,
    pub video_url: String,
    pub audio_url: Option<String>,
    pub video_mime: String,
}

impl Format {
    /// Vertical resolution of the video track, when the manifest declares it.
    pub fn height(&self) -> Option<u32> {
        self.height
    }

    /// True when the format carries a video track.
    pub fn is_video(&self) -> bool {
        self.mime_type.starts_with("video/")
    }

    /// True when the format is audio-only (standalone `audio/*` track).
    pub fn is_audio_only(&self) -> bool {
        self.mime_type.starts_with("audio/")
    }

    /// True when one format muxes video and audio (e.g. itag 18).
    pub fn is_progressive(&self) -> bool {
        self.is_video()
            && (self.mime_type.contains("mp4a")
                || self.mime_type.contains("opus")
                || self.mime_type.contains("vorbis"))
    }

    /// Resolves the usable URL with the process-wide evaluator.
    pub fn resolved_url(&self) -> Result<String, YoutubeError> {
        self.resolved_url_with(yt_script_evaluator())
    }

    /// Resolves with an explicit evaluator (testable / host-scoped).
    pub fn resolved_url_with(
        &self,
        evaluator: Option<&dyn YtScriptEvaluator>,
    ) -> Result<String, YoutubeError> {
        if let Some(url) = &self.url {
            return Ok(url.clone());
        }
        match &self.signature_cipher {
            Some(cipher) => SignatureCipher::parse(cipher)?.resolve_with(evaluator),
            None => Err(YoutubeError::NoUsableFormat),
        }
    }
}

/// Parsed `signatureCipher` payload (`s`, `sp`, `url`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SignatureCipher {
    pub s: String,
    pub sp: String,
    pub url: String,
}

impl SignatureCipher {
    /// Parses the URL-encoded `s=...&sp=...&url=...` query string.
    pub fn parse(input: &str) -> Result<Self, YoutubeError> {
        let mut out = Self {
            s: String::new(),
            sp: "sig".to_string(),
            url: String::new(),
        };
        for pair in input.split('&') {
            let (key, value) = pair.split_once('=').unwrap_or((pair, ""));
            let value = crate::url::percent_decode(value);
            match key {
                "s" => out.s = value,
                "sp" => out.sp = value,
                "url" => out.url = value,
                _ => {}
            }
        }
        if out.s.is_empty() || out.url.is_empty() {
            return Err(YoutubeError::Cipher("missing `s` or `url`".to_string()));
        }
        Ok(out)
    }

    /// Resolves with the process-wide evaluator.
    pub fn resolve(&self) -> Result<String, YoutubeError> {
        self.resolve_with(yt_script_evaluator())
    }

    /// Applies injected transforms, returning `<url>?<sp>=<sig>`.
    pub fn resolve_with(
        &self,
        evaluator: Option<&dyn YtScriptEvaluator>,
    ) -> Result<String, YoutubeError> {
        let evaluator = evaluator.ok_or(YoutubeError::MissingDecrypter)?;
        let mut url = self.url.clone();
        // YouTube's `n` parameter must be rewritten by player JS before use.
        // Match `?n=` / `&n=` only, so params like `channel=`/`duration=` are safe.
        if let Some(marker) = url.find("?n=").or_else(|| url.find("&n=")) {
            let value_start = marker + 3; // after delimiter + "n="
            let rest = &url[value_start..];
            let value_len = rest.find('&').unwrap_or(rest.len());
            if value_len > 0 {
                let value = &rest[..value_len];
                let transformed = evaluator
                    .evaluate("transform_n", value)
                    .map_err(YoutubeError::Cipher)?;
                url.replace_range(value_start..value_start + value_len, &transformed);
            }
        }
        let signature = evaluator
            .evaluate("decrypt_signature", &self.s)
            .map_err(YoutubeError::Cipher)?;
        let separator = if url.contains('?') { '&' } else { '?' };
        url.push(separator);
        url.push_str(&self.sp);
        url.push('=');
        url.push_str(&signature);
        Ok(url)
    }
}

/// Height ceiling used by [`super::PlayerResponse::select_formats`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FormatPreference {
    pub max_height: u32,
}

impl Default for FormatPreference {
    fn default() -> Self {
        Self { max_height: 720 }
    }
}

impl FormatPreference {
    pub const fn new(max_height: u32) -> Self {
        Self { max_height }
    }
}
