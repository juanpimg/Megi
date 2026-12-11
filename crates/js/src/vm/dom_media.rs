//! Backing state for `<video>`/`<audio>` elements and MSE stores in the
//! native VM (WHATWG HTML media elements / W3C MSE). Pure logic ported from
//! the former Boa `runtime/media` state modules; the JS-facing handlers live
//! in `dom_media_api`.

use std::collections::HashMap;

use megi_core::NodeId;

/// Metadata seeded by the resource/decode stage for a media element.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct MediaMetadata {
    pub current_src: String,
    pub duration: f64,
    pub video_width: u32,
    pub video_height: u32,
    pub ready_state: u16,
    pub has_audio: bool,
    pub has_video: bool,
}

/// Read-only point-in-time snapshot exported across the JS bridge.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct MediaSnapshot {
    pub current_src: String,
    pub current_time: f64,
    pub duration: f64,
    pub paused: bool,
    pub ended: bool,
    pub seeking: bool,
    pub volume: f64,
    pub muted: bool,
    pub playback_rate: f64,
    pub loop_enabled: bool,
    pub ready_state: u16,
    pub network_state: u16,
    pub video_width: u32,
    pub video_height: u32,
    pub error_code: u16,
}

impl MediaSnapshot {
    /// Idle state for an element with no backing entry (paused at 0 s).
    pub(crate) fn idle(loop_enabled: bool) -> Self {
        Self {
            current_src: String::new(),
            current_time: 0.0,
            duration: 0.0,
            paused: true,
            ended: false,
            seeking: false,
            volume: 1.0,
            muted: false,
            playback_rate: 1.0,
            loop_enabled,
            ready_state: 0,
            network_state: 0,
            video_width: 0,
            video_height: 0,
            error_code: 0,
        }
    }
}

/// Control mutations dispatched from `HTMLMediaElement` methods and setters.
#[derive(Clone, Copy, Debug)]
pub(crate) enum MediaCommand {
    Play { now_ms: u64, has_loop_attr: bool },
    Pause { now_ms: u64 },
    Seek { target_secs: f64, now_ms: u64 },
    SeekComplete,
    SetVolume(f64),
    SetMuted(bool),
    SetPlaybackRate(f64),
    SetLoop(bool),
    ResetSource,
}

#[derive(Clone, Debug)]
struct MediaElementState {
    metadata: Option<MediaMetadata>,
    current_time: f64,
    paused: bool,
    ended: bool,
    seeking: bool,
    volume: f64,
    muted: bool,
    playback_rate: f64,
    loop_enabled: bool,
    last_clock_ms: Option<u64>,
    error_code: u16,
}

impl Default for MediaElementState {
    fn default() -> Self {
        Self {
            metadata: None,
            current_time: 0.0,
            paused: true,
            ended: false,
            seeking: false,
            volume: 1.0,
            muted: false,
            playback_rate: 1.0,
            loop_enabled: false,
            last_clock_ms: None,
            error_code: 0,
        }
    }
}

/// Per-realm registry of `HTMLMediaElement` playback and metadata state.
#[derive(Default)]
pub(crate) struct MediaStore {
    elements: HashMap<NodeId, MediaElementState>,
}

impl MediaStore {
    pub(crate) fn seed_metadata(&mut self, node: NodeId, meta: MediaMetadata) {
        self.elements.entry(node).or_default().metadata = Some(meta);
    }

    pub(crate) fn seed_mse_metadata(&mut self, node: NodeId, meta: MediaMetadata) {
        self.seed_metadata(node, meta);
    }

    pub(crate) fn clear_mse_metadata(&mut self, node: NodeId) {
        if let Some(entry) = self.elements.get_mut(&node) {
            entry.metadata = None;
        }
    }

    pub(crate) fn apply(&mut self, node: NodeId, cmd: MediaCommand) -> Result<bool, &'static str> {
        let entry = self.elements.entry(node).or_default();
        match cmd {
            MediaCommand::Play {
                now_ms,
                has_loop_attr,
            } => {
                if has_loop_attr {
                    entry.loop_enabled = true;
                }
                let was_paused = entry.paused;
                if entry.ended {
                    entry.current_time = 0.0;
                    entry.ended = false;
                }
                entry.paused = false;
                // WHATWG HTML §4.8.11.8: a redundant `play()` keeps elapsed time.
                if was_paused || entry.last_clock_ms.is_none() {
                    entry.last_clock_ms = Some(now_ms);
                }
                Ok(was_paused)
            }
            MediaCommand::Pause { now_ms } => {
                if !entry.paused {
                    Self::advance_entry(entry, now_ms);
                }
                let was_playing = !entry.paused;
                entry.paused = true;
                entry.last_clock_ms = None;
                Ok(was_playing)
            }
            MediaCommand::Seek {
                target_secs,
                now_ms,
            } => {
                if !target_secs.is_finite() {
                    return Err("non-finite currentTime");
                }
                let clamped = target_secs.max(0.0);
                let duration = entry.metadata.as_ref().map(|m| m.duration).unwrap_or(0.0);
                entry.current_time = if duration > 0.0 {
                    clamped.min(duration)
                } else {
                    clamped
                };
                entry.ended =
                    duration > 0.0 && entry.current_time >= duration && !entry.loop_enabled;
                entry.seeking = true;
                if entry.ended {
                    entry.paused = true;
                    entry.last_clock_ms = None;
                } else if !entry.paused {
                    entry.last_clock_ms = Some(now_ms);
                }
                Ok(false)
            }
            MediaCommand::SetVolume(volume) => {
                if !volume.is_finite() || !(0.0..=1.0).contains(&volume) {
                    return Err("volume must be within [0.0, 1.0]");
                }
                entry.volume = volume;
                Ok(false)
            }
            MediaCommand::SetMuted(muted) => {
                entry.muted = muted;
                Ok(false)
            }
            MediaCommand::SetPlaybackRate(rate) => {
                if !rate.is_finite() {
                    return Err("non-finite playbackRate");
                }
                entry.playback_rate = rate;
                Ok(false)
            }
            MediaCommand::SetLoop(enabled) => {
                entry.loop_enabled = enabled;
                Ok(false)
            }
            MediaCommand::SeekComplete => {
                entry.seeking = false;
                Ok(false)
            }
            MediaCommand::ResetSource => {
                entry.current_time = 0.0;
                entry.paused = true;
                entry.ended = false;
                entry.seeking = false;
                entry.last_clock_ms = None;
                entry.error_code = 0;
                Ok(false)
            }
        }
    }

    pub(crate) fn snapshot(&self, node: NodeId, has_loop_attr: bool) -> MediaSnapshot {
        let Some(entry) = self.elements.get(&node) else {
            return MediaSnapshot::idle(has_loop_attr);
        };
        let meta = entry.metadata.as_ref();
        MediaSnapshot {
            current_src: meta.map(|m| m.current_src.clone()).unwrap_or_default(),
            current_time: entry.current_time,
            duration: meta.map(|m| m.duration).unwrap_or(0.0),
            paused: entry.paused,
            ended: entry.ended,
            seeking: entry.seeking,
            volume: entry.volume,
            muted: entry.muted,
            playback_rate: entry.playback_rate,
            loop_enabled: entry.loop_enabled || has_loop_attr,
            ready_state: meta.map(|m| m.ready_state).unwrap_or(0),
            network_state: if meta.is_some() { 1 } else { 0 },
            video_width: meta.map(|m| m.video_width).unwrap_or(0),
            video_height: meta.map(|m| m.video_height).unwrap_or(0),
            error_code: entry.error_code,
        }
    }

    /// Advances active media clocks to `now_ms`; returns events to dispatch.
    pub(crate) fn advance_clock(&mut self, now_ms: u64) -> Vec<(NodeId, &'static str)> {
        let mut events = Vec::new();
        for (&node, entry) in &mut self.elements {
            if entry.paused || entry.ended {
                continue;
            }
            if Self::advance_entry(entry, now_ms) {
                events.push((node, "timeupdate"));
                events.push((node, "ended"));
            } else if entry.last_clock_ms.is_some() {
                events.push((node, "timeupdate"));
            }
        }
        events
    }

    fn advance_entry(entry: &mut MediaElementState, now_ms: u64) -> bool {
        let Some(prev) = entry.last_clock_ms else {
            entry.last_clock_ms = Some(now_ms);
            return false;
        };
        if now_ms <= prev {
            return false;
        }
        let dt_secs = (now_ms - prev) as f64 / 1000.0;
        entry.last_clock_ms = Some(now_ms);
        entry.current_time = (entry.current_time + dt_secs * entry.playback_rate).max(0.0);
        let duration = entry.metadata.as_ref().map(|m| m.duration).unwrap_or(0.0);
        if duration > 0.0 && entry.current_time >= duration {
            if entry.loop_enabled {
                entry.current_time %= duration;
                return false;
            }
            entry.current_time = duration;
            entry.ended = true;
            entry.paused = true;
            entry.last_clock_ms = None;
            return true;
        }
        false
    }

    /// Current playback position in seconds for each tracked element.
    #[cfg_attr(not(feature = "native-vm"), allow(dead_code))]
    pub(crate) fn playback_positions(&self) -> HashMap<NodeId, f64> {
        self.elements
            .iter()
            .map(|(&id, entry)| (id, entry.current_time))
            .collect()
    }
}

fn mime_codecs(mime: &str) -> (String, Vec<String>) {
    let trimmed = mime.trim();
    let mut parts = trimmed.split(';');
    let essence = parts.next().unwrap_or("").trim().to_ascii_lowercase();
    let mut codecs_val = String::new();
    for param in parts {
        let p = param.trim();
        if let Some((k, v)) = p.split_once('=')
            && k.trim().eq_ignore_ascii_case("codecs")
        {
            codecs_val = v.trim().trim_matches('"').trim_matches('\'').to_owned();
        }
    }
    let tokens = codecs_val
        .split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToOwned::to_owned)
        .collect();
    (essence, tokens)
}

/// Classifies MIME + codecs per WHATWG HTML §4.8.2 (ported classifier).
pub(super) fn can_play_type_mime_with(mime: &str, external: bool) -> &'static str {
    if mime.trim().is_empty() {
        return "";
    }
    let (essence, tokens) = mime_codecs(mime);
    match essence.as_str() {
        "video/webm" => {
            if tokens.is_empty() {
                return "maybe";
            }
            let mut video = false;
            for token in &tokens {
                let base = token.split('.').next().unwrap_or(token);
                match base.to_ascii_lowercase().as_str() {
                    "vp8" => video = true,
                    "vp9" | "vp09" | "av01" if external => video = true,
                    "opus" | "vorbis" if external => {}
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
            if tokens.is_empty() {
                // Bare supported container is "maybe" when a decoder exists.
                if external { "maybe" } else { "" }
            } else if external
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
        _ => "",
    }
}

/// W3C MSE §3.1 codec support check for `MediaSource.isTypeSupported`.
pub(super) fn is_mse_type_supported(mime: &str, external: bool) -> bool {
    if mime.trim().is_empty() {
        return false;
    }
    let (essence, tokens) = mime_codecs(mime);
    let lower: Vec<String> = tokens.iter().map(|t| t.to_ascii_lowercase()).collect();
    match essence.as_str() {
        "video/mp4" | "audio/mp4" => {
            external
                && !lower.is_empty()
                && lower.iter().all(|c| {
                    matches!(
                        c.split('.').next().unwrap_or(""),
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
        }
        "video/webm" => {
            if lower.is_empty() {
                return true;
            }
            let mut video = false;
            for c in &lower {
                match c.split('.').next().unwrap_or("") {
                    "vp8" => video = true,
                    "vp9" | "vp09" | "av01" if external => video = true,
                    "opus" | "vorbis" if external => {}
                    _ => return false,
                }
            }
            video
        }
        "audio/webm" => {
            external
                && !lower.is_empty()
                && lower
                    .iter()
                    .all(|c| matches!(c.as_str(), "opus" | "vorbis"))
        }
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::can_play_type_mime_with;

    #[test]
    fn bare_mp4_is_maybe_only_with_external_codecs() {
        // WHATWG HTML §4.8.2: a supported container without codecs is
        // "maybe" (only when a decoder is actually available).
        assert_eq!(can_play_type_mime_with("video/mp4", true), "maybe");
        assert_eq!(can_play_type_mime_with("audio/mp4", true), "maybe");
        assert_eq!(can_play_type_mime_with("video/mp4", false), "");
        assert_eq!(
            can_play_type_mime_with("video/mp4; codecs=\"avc1.42E01E\"", true),
            "probably"
        );
        assert_eq!(can_play_type_mime_with("video/zzz", true), "");
    }
}
