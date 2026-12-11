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
    for (iframe, frame) in frames.iter_mut() {
        if ran >= max_steps {
            break;
        }
        if !frame.sandbox.allow_scripts {
            frame.scripts_ran = true;
            continue;
        }
        if !frame.scripts_ran {
            let scripts: Vec<String> = {
                let doc_arc = frame.runtime.document();
                let doc = doc_arc.lock().unwrap_or_else(PoisonError::into_inner);
                doc.get_elements_by_tag_name("script")
                    .into_iter()
                    .map(|sid| doc.text_content(sid))
                    .filter(|s| !s.trim().is_empty())
                    .collect()
            };
            let mut completed = true;
            while frame.scripts_done < scripts.len() {
                if ran >= max_steps {
                    completed = false;
                    break;
                }
                let src = scripts[frame.scripts_done].clone();
                let _ = frame.runtime.eval(&src);
                ran = ran.saturating_add(1);
                frame.scripts_done += 1;
            }
            if completed {
                frame.scripts_ran = true;
            }
        }
        // Parent-to-child messages queued during the parent script turn:
        // take only this frame's queue, and put back whatever the budget
        // could not deliver so nothing is dropped.
        let msgs = {
            let mut st = parent_state.lock().unwrap_or_else(PoisonError::into_inner);
            st.frame_inboxes.remove(iframe)
        };
        if let Some(msgs) = msgs {
            let funcs = {
                let child_state = frame.runtime.host_state();
                let st = child_state.lock().unwrap_or_else(PoisonError::into_inner);
                st.listeners
                    .get(&(ListenerTarget::Window, "message".to_owned()))
                    .cloned()
                    .unwrap_or_default()
            };
            let mut remaining: Vec<(String, String)> = Vec::new();
            for (json, origin) in msgs {
                if ran >= max_steps {
                    remaining.push((json, origin));
                    continue;
                }
                let ev = make_message_event(&mut frame.runtime.vm, &json, &origin);
                for func in &funcs {
                    if ran >= max_steps {
                        break;
                    }
                    frame.runtime.vm.queue_callback(
                        func.func,
                        Value::Obj(frame.runtime.vm.global_obj),
                        vec![ev],
                    );
                    ran = ran.saturating_add(1);
                }
            }
            if !remaining.is_empty() {
                let mut st = parent_state.lock().unwrap_or_else(PoisonError::into_inner);
                let entry = st.frame_inboxes.entry(*iframe).or_default();
                entry.splice(0..0, remaining);
            }
        }
        frame.runtime.run_timers();
        frame.runtime.run_microtasks();
    }

    // Child-to-parent messages: dispatch on the parent window, within the
    // same budget; undelivered messages stay queued in the child inbox.
    let mut delivered_any = false;
    for frame in frames.values() {
        if ran >= max_steps {
            break;
        }
        let msgs: Vec<(String, String)> = {
            let mut inbox = frame
                .parent_inbox
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            std::mem::take(&mut *inbox)
        };
        if msgs.is_empty() {
            continue;
        }
        let funcs = {
            let st = parent_state.lock().unwrap_or_else(PoisonError::into_inner);
            st.listeners
                .get(&(ListenerTarget::Window, "message".to_owned()))
                .cloned()
                .unwrap_or_default()
        };
        let mut remaining: Vec<(String, String)> = Vec::new();
        for (json, origin) in msgs {
            if ran >= max_steps {
                remaining.push((json, origin));
                continue;
            }
            let ev = make_message_event(&mut parent_rt.vm, &json, &origin);
            for func in &funcs {
                if ran >= max_steps {
                    break;
                }
                parent_rt.vm.queue_callback(
                    func.func,
                    Value::Obj(parent_rt.vm.global_obj),
                    vec![ev],
                );
                ran = ran.saturating_add(1);
                delivered_any = true;
            }
        }
        if !remaining.is_empty() {
            let mut inbox = frame
                .parent_inbox
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            inbox.splice(0..0, remaining);
        }
    }
    if delivered_any {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn undelivered_frame_messages_survive_a_zero_budget() {
        let parent_doc =
            megi_html::parse_document("<html><body><iframe id='f'></iframe></body></html>", false);
        let iframe = parent_doc.get_element_by_id("f").expect("iframe");
        let mut parent_rt = DomRuntime::new(parent_doc, "https://parent.test/");
        let child_doc = megi_html::parse_document(
            "<html><body><script>window.__got='';              window.addEventListener('message', function (e) { window.__got = e.data; });             </script></body></html>",
            false,
        );
        let child = make_frame(child_doc, "about:blank".to_owned(), SandboxFlags::default());
        let mut frames: HashMap<NodeId, ChildFrameState> = HashMap::new();
        frames.insert(iframe, child);
        let state = parent_rt.host_state();
        {
            let mut st = state.lock().unwrap_or_else(PoisonError::into_inner);
            st.frame_inboxes
                .insert(iframe, vec![("\"hi\"".to_owned(), "null".to_owned())]);
        }
        run_frame_tasks(&mut parent_rt, &state, &mut frames, 0).expect("zero budget");
        {
            let st = state.lock().unwrap_or_else(PoisonError::into_inner);
            assert_eq!(
                st.frame_inboxes.get(&iframe).map(Vec::len),
                Some(1),
                "undelivered frame message must stay queued"
            );
        }
        run_frame_tasks(&mut parent_rt, &state, &mut frames, 10).expect("deliver");
        let child = frames.get_mut(&iframe).expect("child frame");
        assert_eq!(child.runtime.eval("window.__got").expect("child got"), "hi");
    }
}
