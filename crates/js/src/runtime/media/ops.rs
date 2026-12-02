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
/// types where every codec has a real decoder: VP8 keyframes (with an optional RFC 6381 §3.3
/// profile suffix), WAVE PCM/float, native FLAC. Any other codec token — `vp9`, `av01.*`,
/// `avc1.*`, `opus`, `vorbis` — answers `""` (not supported), because WHATWG HTML §4.8.11
/// defines the media resource as the whole thing the type string names: a WebM whose audio
/// track is Opus would play silent, so it is not a resource this engine can play. `"maybe"` is
/// only for `video/webm` with no `codecs` parameter at all.
pub(crate) fn can_play_type_mime(mime: &str) -> &'static str {
    can_play_type_mime_with(mime, super::external_media_codecs())
}

pub(crate) fn can_play_type_mime_with(mime: &str, external: bool) -> &'static str {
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
    let tokens: Vec<&str> = codecs_val
        .split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .collect();
    match essence.as_str() {
        "video/webm" => {
            if tokens.is_empty() {
                return "maybe";
            }
            let mut video = false;
            for token in tokens {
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
