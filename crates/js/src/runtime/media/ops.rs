//! Free-codec `canPlayType` MIME classifier and `Copy` host capability table (`MediaOps`).

use boa_engine::Context;

use super::state::MediaSnapshot;

/// Input operation sent across `MediaOps::mutate` without leaking clock/state details.
#[derive(Clone, Copy, Debug)]
pub(crate) enum MediaAction {
    Play,
    Pause,
    Seek(f64),
    SetVolume(f64),
    SetMuted(bool),
    SetPlaybackRate(f64),
    SetLoop(bool),
    ResetSource,
}

/// Classifies MIME + optional `codecs="..."` parameter per WHATWG HTML §4.8.11.3.
pub(crate) fn can_play_type_mime(mime: &str) -> &'static str {
    let trimmed = mime.trim();
    if trimmed.is_empty() {
        return "";
    }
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
    let all_supported = |allowed: &[&str]| {
        let mut saw = false;
        for c in codecs_val
            .split(',')
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            saw = true;
            let lc = c.to_ascii_lowercase();
            let base = lc.split('.').next().unwrap_or("");
            if !allowed.contains(&lc.as_str()) && !allowed.contains(&base) {
                return false;
            }
        }
        saw
    };

    match essence.as_str() {
        "video/webm" => {
            if codecs_val.is_empty() {
                "maybe"
            } else if all_supported(&["vp8", "vorbis", "opus"]) {
                "probably"
            } else {
                ""
            }
        }
        "audio/webm" => {
            if codecs_val.is_empty() {
                "maybe"
            } else if all_supported(&["vorbis", "opus"]) {
                "probably"
            } else {
                ""
            }
        }
        "audio/wav" | "audio/x-wav" | "audio/wave" | "audio/flac" | "audio/x-flac" => "probably",
        "audio/ogg" | "application/ogg" => {
            if codecs_val.is_empty() {
                "maybe"
            } else if all_supported(&["opus", "vorbis", "flac"]) {
                "probably"
            } else {
                ""
            }
        }
        _ => "",
    }
}

/// Narrow `Copy` capability table stored in `HostDefined` (installed by `globals::media_ops`).
#[derive(Clone, Copy)]
pub(crate) struct MediaOps {
    pub(crate) snapshot: fn(&mut Context, u32) -> MediaSnapshot,
    pub(crate) mutate: fn(&mut Context, u32, MediaAction) -> Result<bool, &'static str>,
    pub(crate) first_source: fn(&mut Context, u32) -> String,
}

impl MediaOps {
    pub(crate) fn install(context: &mut Context, ops: Self) {
        let _ = context.insert_data(ops);
    }

    pub(crate) fn from_context(context: &Context) -> Option<Self> {
        context.get_data::<Self>().copied()
    }
}
