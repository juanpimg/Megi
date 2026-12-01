//! Free-codec `canPlayType` MIME classifier and `Copy` host capability table (`MediaOps`).

use boa_engine::Context;

use super::state::MediaSnapshot;

/// Input operation sent across `MediaOps::mutate` without leaking clock/state details.
#[derive(Clone, Copy, Debug)]
pub(crate) enum MediaAction {
    Play,
    Pause,
    Seek(f64),
    SeekComplete,
    SetVolume(f64),
    SetMuted(bool),
    SetPlaybackRate(f64),
    SetLoop(bool),
    ResetSource,
}

/// Classifies MIME + optional `codecs="..."` parameter per WHATWG HTML §4.8.2.
///
/// Mirrors `megi_image::media::can_play_type` (the crates are siblings in the DAG, so the table
/// is duplicated rather than imported); both must answer identically or the engine would tell
/// script something different from what the decoder pipeline does. `"probably"` is reserved for
/// types where every codec has a real decoder: VP8 keyframes, WAVE PCM/float, native FLAC.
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
    match essence.as_str() {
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
                let lower = token.to_ascii_lowercase();
                match lower.split('.').next().unwrap_or("") {
                    "vp8" => video = true,
                    "opus" | "vorbis" => silent_audio = true,
                    _ => return "",
                }
            }
            // VP8 keyframes decode; an Opus/Vorbis track never becomes PCM, so the resource
            // would play silently: `"maybe"` is the honest answer, not `"probably"`.
            match (video, silent_audio) {
                (true, false) => "probably",
                (true, true) => "maybe",
                (false, _) => "",
            }
        }
        // No WebM audio track is ever demuxed into samples.
        "audio/webm" => "",
        "audio/wav" | "audio/x-wav" | "audio/wave" | "audio/flac" | "audio/x-flac" => "probably",
        // The Ogg demuxer parses headers for timing only; it never produces PCM.
        "audio/ogg" | "application/ogg" => "",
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
