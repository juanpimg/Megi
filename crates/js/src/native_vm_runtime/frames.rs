//! Multi-frame `<iframe>` execution (`init_connected_frames`, `run_frame_tasks`,
//! `snapshot_frame_documents`) for Boa-free [`JsRuntime`].
//!
//! Child realms live in the parent `NativeHostState` (`child_frames`) so the
//! VM's `contentDocument`/`contentWindow` accessors can reach them during
//! script execution; this module owns their lifecycle at checkpoints.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};

use megi_core::{Document, NodeId};

use crate::error::JsError;
use crate::host::SandboxFlags;
use crate::vm::dom_frame_bridge::{
    ChildFrameState, ensure_child_frame, make_child_frame, make_message_event,
};
use crate::vm::dom_host_state::{ListenerTarget, NativeHostState};
use crate::vm::{DomRuntime, Value};

/// Scans `parent_doc` for `<iframe>` elements and seeds child realms
/// (srcdoc/loader-backed), matching the lazy accessors' creation path.
pub(super) fn init_connected_frames(
    parent_state: &Arc<Mutex<NativeHostState>>,
    parent_doc: &Document,
) {
    for nid in parent_doc.get_elements_by_tag_name("iframe") {
        ensure_child_frame(parent_state, parent_doc, nid);
    }
}

/// Executes pending inline `<script>`s, timers, and cross-realm message
/// deliveries inside connected child frames, then delivers child-to-parent
/// messages to the parent window listeners.
pub(super) fn run_frame_tasks(
    parent_rt: &mut DomRuntime,
    parent_state: &Arc<Mutex<NativeHostState>>,
    frames: &mut HashMap<NodeId, ChildFrameState>,
    max_steps: usize,
) -> Result<usize, JsError> {
    let mut ran = 0_usize;
    let inboxes = {
        let mut st = parent_state.lock().unwrap_or_else(PoisonError::into_inner);
        std::mem::take(&mut st.frame_inboxes)
    };
    for (iframe, frame) in frames.iter_mut() {
        if ran >= max_steps {
            break;
        }
        if !frame.sandbox.allow_scripts {
            frame.scripts_ran = true;
            continue;
        }
        if !frame.scripts_ran {
            frame.scripts_ran = true;
            let scripts: Vec<String> = {
                let doc_arc = frame.runtime.document();
                let doc = doc_arc.lock().unwrap_or_else(PoisonError::into_inner);
                doc.get_elements_by_tag_name("script")
                    .into_iter()
                    .map(|sid| doc.text_content(sid))
                    .filter(|s| !s.trim().is_empty())
                    .collect()
            };
            for src in scripts {
                if ran >= max_steps {
                    break;
                }
                let _ = frame.runtime.eval(&src);
                ran = ran.saturating_add(1);
            }
        }
        // Parent-to-child messages queued during the parent script turn.
        if let Some(msgs) = inboxes.get(iframe) {
            let funcs = {
                let child_state = frame.runtime.host_state();
                let st = child_state.lock().unwrap_or_else(PoisonError::into_inner);
                st.listeners
                    .get(&(ListenerTarget::Window, "message".to_owned()))
                    .cloned()
                    .unwrap_or_default()
            };
            for (json, origin) in msgs {
                let ev = make_message_event(&mut frame.runtime.vm, json, origin);
                for func in &funcs {
                    frame.runtime.vm.queue_callback(
                        func.0,
                        Value::Obj(frame.runtime.vm.global_obj),
                        vec![ev],
                    );
                    ran = ran.saturating_add(1);
                }
            }
        }
        frame.runtime.run_timers();
        frame.runtime.run_microtasks();
    }

    // Child-to-parent messages: dispatch on the parent window.
    let mut parent_deliveries: Vec<(String, String)> = Vec::new();
    for frame in frames.values() {
        let mut inbox = frame
            .parent_inbox
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        parent_deliveries.append(&mut inbox);
    }
    if !parent_deliveries.is_empty() {
        let funcs = {
            let st = parent_state.lock().unwrap_or_else(PoisonError::into_inner);
            st.listeners
                .get(&(ListenerTarget::Window, "message".to_owned()))
                .cloned()
                .unwrap_or_default()
        };
        for (json, origin) in &parent_deliveries {
            let ev = make_message_event(&mut parent_rt.vm, json, origin);
            for func in &funcs {
                parent_rt
                    .vm
                    .queue_callback(func.0, Value::Obj(parent_rt.vm.global_obj), vec![ev]);
                ran = ran.saturating_add(1);
            }
        }
        parent_rt.run_microtasks();
    }
    Ok(ran)
}

/// Snapshots each live child frame document with its sandbox flags and URL.
pub(super) fn snapshot_frame_documents(
    frames: &HashMap<NodeId, ChildFrameState>,
) -> Vec<(NodeId, Document, SandboxFlags, String)> {
    frames
        .iter()
        .map(|(&nid, f)| {
            let doc = f
                .runtime
                .document()
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .clone();
            (nid, doc, f.sandbox, f.url.clone())
        })
        .collect()
}

/// Builds a child frame from a pre-parsed document (pipeline preloads).
pub(super) fn make_frame(
    document: Document,
    url: String,
    sandbox: SandboxFlags,
) -> ChildFrameState {
    make_child_frame(document, url, sandbox)
}
