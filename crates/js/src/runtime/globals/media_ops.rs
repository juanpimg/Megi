//! Capability table builder for `HTMLMediaElement` (`MediaOps`), kept out of `install.rs`.

use boa_engine::Context;
use megi_core::NodeId;

use crate::error::JsError;
use crate::host::{Host, host_cell, host_ref};
use crate::runtime::media::{
    MediaAction, MediaCommand, MediaOps, MediaSnapshot, can_play_type_mime, install_js,
};

fn element_has_loop(host: &Host, node: NodeId) -> bool {
    host.document
        .try_node(node)
        .and_then(|n| n.as_element())
        .is_some_and(|el| el.attributes.iter().any(|a| a.local_name == "loop"))
}

/// Reads the media element state for `handle`.
///
/// Returns the element's snapshot, or [`MediaSnapshot::idle`] when the handle is not a known
/// node. A media getter must not abort the JS call because bookkeeping is momentarily missing.
fn snapshot_media(context: &mut Context, handle: u32) -> MediaSnapshot {
    let Ok(host) = host_ref(context) else {
        // Degrade honestly instead of aborting the getter: without host state there is no
        // element to report on, so answer with the idle snapshot.
        return MediaSnapshot::idle(false);
    };
    let Ok(node) = host.node_for_handle(handle) else {
        return host.media.snapshot(host.document.root(), false);
    };
    host.media.snapshot(node, element_has_loop(&host, node))
}

pub(super) fn install_media(context: &mut Context) -> Result<(), JsError> {
    MediaOps::install(
        context,
        MediaOps {
            snapshot: snapshot_media,
            mutate: |ctx, handle, action| {
                let Ok(mut h) = host_cell(ctx) else {
                    return Err("missing host");
                };
                let node = h
                    .node_for_handle(handle)
                    .map_err(|_| "invalid media handle")?;
                let now_ms = h.now_ms();
                let cmd = match action {
                    MediaAction::Play => MediaCommand::Play {
                        now_ms,
                        has_loop_attr: element_has_loop(&h, node),
                    },
                    MediaAction::Pause => MediaCommand::Pause { now_ms },
                    MediaAction::Seek(target_secs) => MediaCommand::Seek {
                        target_secs,
                        now_ms,
                    },
                    MediaAction::SeekComplete => MediaCommand::SeekComplete,
                    MediaAction::SetVolume(v) => MediaCommand::SetVolume(v),
                    MediaAction::SetMuted(b) => MediaCommand::SetMuted(b),
                    MediaAction::SetPlaybackRate(r) => MediaCommand::SetPlaybackRate(r),
                    MediaAction::SetLoop(b) => MediaCommand::SetLoop(b),
                    MediaAction::ResetSource => MediaCommand::ResetSource,
                };
                h.media.apply(node, cmd)
            },
            first_source: |ctx, handle| {
                let Ok(host) = host_ref(ctx) else {
                    return String::new();
                };
                let Ok(node) = host.node_for_handle(handle) else {
                    return String::new();
                };
                for child in host.document.children(node) {
                    let Some(el) = host.document.try_node(child).and_then(|n| n.as_element())
                    else {
                        continue;
                    };
                    if !el.local_name.eq_ignore_ascii_case("source") {
                        continue;
                    }
                    let src = el
                        .attributes
                        .iter()
                        .find(|a| a.local_name.eq_ignore_ascii_case("src"))
                        .map(|a| a.value.as_str())
                        .unwrap_or("");
                    if src.is_empty() {
                        continue;
                    }
                    let mime = el
                        .attributes
                        .iter()
                        .find(|a| a.local_name.eq_ignore_ascii_case("type"))
                        .map(|a| a.value.as_str())
                        .unwrap_or("");
                    if mime.is_empty() || !can_play_type_mime(mime).is_empty() {
                        return src.to_owned();
                    }
                }
                String::new()
            },
        },
    );
    install_js(context).map_err(JsError::Internal)?;
    super::audio_ops::install_audio(context)
}

#[cfg(test)]
mod tests {
    use super::snapshot_media;
    use crate::runtime::media::MediaSnapshot;

    #[test]
    fn snapshot_without_host_data_degrades_to_the_idle_state() {
        let mut context = boa_engine::Context::default();
        let snapshot = snapshot_media(&mut context, 1);
        assert_eq!(snapshot, MediaSnapshot::idle(false));
        assert!(snapshot.paused);
        assert_eq!(snapshot.volume, 1.0);
    }
}
