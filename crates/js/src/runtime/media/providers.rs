//! Injected media decode provider contract for MSE segments (YouTube plan Task 1).
//!
//! Keeps `megi-js` decoupled from `megi-image` per the workspace DAG: the embedder installs
//! a closure that decodes raw fMP4/WebM bytes into owned RGBA frames and interleaved PCM samples.

use std::sync::Arc;

/// One decoded video frame supplied by the host media decode provider.
#[derive(Clone, Debug, PartialEq)]
pub struct MediaFrameView {
    /// Presentation timestamp in seconds relative to segment start.
    pub pts_secs: f64,
    /// Frame width in pixels.
    pub width: u32,
    /// Frame height in pixels.
    pub height: u32,
    /// Straight RGBA8 pixel buffer (`width * height * 4` bytes).
    pub rgba: Vec<u8>,
}

/// Decoded video frames and PCM audio returned by [`MediaDecodeProvider`].
#[derive(Clone, Debug, Default, PartialEq)]
pub struct DecodedMediaView {
    /// Total duration of the decoded payload in seconds.
    pub duration_secs: f64,
    /// Intrinsic video width in pixels (0 for audio-only payloads).
    pub width: u32,
    /// Intrinsic video height in pixels (0 for audio-only payloads).
    pub height: u32,
    /// Ordered video frames by ascending `pts_secs`.
    pub frames: Vec<MediaFrameView>,
    /// Audio sample rate in Hz (0 when there is no audio track).
    pub sample_rate: u32,
    /// Interleaved channel count (0 when there is no audio track).
    pub channels: u16,
    /// Interleaved `f32` PCM samples normalized to `[-1.0, 1.0]`.
    pub pcm: Vec<f32>,
}

/// Host-supplied decoder for appended MSE containers (fMP4 / WebM).
pub type MediaDecodeProvider =
    Arc<dyn Fn(&[u8], &str) -> Result<DecodedMediaView, String> + Send + Sync>;

impl crate::host::Host {
    /// Installs the host media decode provider used by MSE `SourceBuffer` decoding.
    pub fn set_media_decode_provider(&mut self, provider: MediaDecodeProvider) {
        self.media_decode_provider = Some(provider);
    }

    /// Clones the installed decode provider, if any, so callers can drop host borrows first.
    #[must_use]
    pub fn media_decode_provider(&self) -> Option<MediaDecodeProvider> {
        self.media_decode_provider.as_ref().map(Arc::clone)
    }

    /// Invokes the installed decode provider on `bytes` and `mime`, returning `None` if absent.
    pub fn decode_media(
        &self,
        bytes: &[u8],
        mime: &str,
    ) -> Option<Result<DecodedMediaView, String>> {
        self.media_decode_provider
            .as_ref()
            .map(|provider| provider(bytes, mime))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::host::Host;
    use megi_core::Document;

    #[test]
    fn host_decode_media_invokes_installed_provider() {
        let mut host = Host::new(Document::new(), "https://example.test/".to_owned());
        assert!(host.decode_media(b"x", "video/webm").is_none());
        host.set_media_decode_provider(Arc::new(|bytes, _| {
            Ok(DecodedMediaView {
                width: bytes.len() as u32,
                ..DecodedMediaView::default()
            })
        }));
        let res = host.decode_media(b"abc", "video/webm").expect("installed");
        assert_eq!(res.expect("ok").width, 3);
    }
}
