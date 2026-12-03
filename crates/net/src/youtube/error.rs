//! Errors and the injected JavaScript evaluator for YouTube resolution.

use std::fmt;
use std::sync::{Arc, OnceLock};

/// Errors from id validation, Innertube I/O, parsing and cipher resolution.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum YoutubeError {
    InvalidVideoId(String),
    InvalidUrl(String),
    Http(String),
    BadStatus { status: u16, reason: String },
    Json(String),
    MissingPlayerResponse,
    Unplayable { status: String, reason: String },
    MissingDecrypter,
    Cipher(String),
    NoUsableFormat,
}

impl fmt::Display for YoutubeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidVideoId(v) => write!(f, "invalid YouTube video id `{v}`"),
            Self::InvalidUrl(e) => write!(f, "invalid Innertube URL: {e}"),
            Self::Http(e) => write!(f, "Innertube request failed: {e}"),
            Self::BadStatus { status, reason } => {
                write!(f, "Innertube returned HTTP {status} ({reason})")
            }
            Self::Json(e) => write!(f, "invalid playerResponse JSON: {e}"),
            Self::MissingPlayerResponse => write!(f, "ytInitialPlayerResponse not found in HTML"),
            Self::Unplayable { status, reason } => {
                write!(f, "video is not playable ({status}): {reason}")
            }
            Self::MissingDecrypter => {
                write!(
                    f,
                    "format uses signatureCipher but no YtScriptEvaluator is installed"
                )
            }
            Self::Cipher(e) => write!(f, "signature/n transform failed: {e}"),
            Self::NoUsableFormat => write!(f, "no decodable video format in playerResponse"),
        }
    }
}

impl std::error::Error for YoutubeError {}

/// Applies the player-JS `signatureCipher` / `n` transforms.
///
/// Defined here so `net` never depends on a JavaScript engine: the host injects
/// an implementation (backed by `megi-js`) when it wants ciphered formats.
pub trait YtScriptEvaluator: Send + Sync {
    /// `op` is `decrypt_signature` or `transform_n`; `input` is the value.
    fn evaluate(&self, op: &str, input: &str) -> Result<String, String>;
}

static YT_EVALUATOR: OnceLock<Arc<dyn YtScriptEvaluator>> = OnceLock::new();

/// Installs the process-wide evaluator. The first call wins; later calls ignored.
pub fn set_yt_script_evaluator<E: YtScriptEvaluator + 'static>(evaluator: E) {
    let _ = YT_EVALUATOR.set(Arc::new(evaluator));
}

/// Returns the installed evaluator, if any. Without one ciphered formats fail
/// with [`YoutubeError::MissingDecrypter`] rather than yielding broken URLs.
pub fn yt_script_evaluator() -> Option<&'static dyn YtScriptEvaluator> {
    YT_EVALUATOR
        .get()
        .map(|e| e.as_ref() as &dyn YtScriptEvaluator)
}
