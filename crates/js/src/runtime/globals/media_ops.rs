//! Capability table builder for `HTMLMediaElement` (`MediaOps`), kept out of `install.rs`.

use boa_engine::Context;
use megi_core::NodeId;

use crate::error::JsError;
use crate::host::{Host, host_cell, host_ref};
use crate::runtime::media::{MediaAction, MediaCommand, MediaOps, can_play_type_mime, install_js};

fn element_has_loop(host: &Host, node: NodeId) -> bool {
    host.document
        .try_node(node)
        .and_then(|n| n.as_element())
        .is_some_and(|el| el.attributes.iter().any(|a| a.local_name == "loop"))
}

pub(super) fn install_media(context: &mut Context) -> Result<(), JsError> {
    MediaOps::install(
        context,
        MediaOps {
            snapshot: |ctx, handle| {
                let host = host_ref(ctx).expect("host");
                let Ok(node) = host.node_for_handle(handle) else {
                    return host.media.snapshot(host.document.root(), false);
                };
                host.media.snapshot(node, element_has_loop(&host, node))
            },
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
    install_js(context).map_err(JsError::Internal)
}
