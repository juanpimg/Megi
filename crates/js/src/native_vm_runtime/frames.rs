//! Multi-frame `<iframe>` execution (`init_connected_frames`, `run_frame_tasks`,
//! `snapshot_frame_documents`) for Boa-free [`JsRuntime`].

use std::collections::HashMap;
use std::sync::PoisonError;

use megi_core::{Document, NodeId};

use crate::error::JsError;
use crate::host::SandboxFlags;
use crate::providers::FrameLoader;
use crate::vm::DomRuntime;

/// One connected child `<iframe>` realm.
pub(super) struct ChildFrame {
    pub runtime: DomRuntime,
    pub sandbox: SandboxFlags,
    pub url: String,
    pub scripts_ran: bool,
}

/// Scans `parent_doc` for `<iframe>` elements, loads `srcdoc` or `src`, and seeds realms.
pub(super) fn init_connected_frames(
    parent_doc: &Document,
    frame_loader: Option<&FrameLoader>,
    frames: &mut HashMap<NodeId, ChildFrame>,
) {
    for nid in parent_doc.get_elements_by_tag_name("iframe") {
        if frames.contains_key(&nid) {
            continue;
        }
        let Some(el) = parent_doc.try_node(nid).and_then(|n| n.as_element()) else {
            continue;
        };
        let sandbox = el
            .get_attribute("sandbox")
            .map_or_else(SandboxFlags::default, SandboxFlags::from_attribute);
        let (url, child_doc) = if let Some(srcdoc) = el.get_attribute("srcdoc") {
            let parsed = megi_html::parse_document(srcdoc, false);
            ("about:srcdoc".to_owned(), parsed)
        } else if let Some(src) = el.get_attribute("src")
            && let Some(loader) = frame_loader
            && let Ok((resolved, html)) = loader(src)
        {
            let parsed = megi_html::parse_document(&html, false);
            (resolved, parsed)
        } else {
            ("about:blank".to_owned(), Document::new())
        };
        frames.insert(
            nid,
            ChildFrame {
                runtime: DomRuntime::new(child_doc, url.clone()),
                sandbox,
                url,
                scripts_ran: false,
            },
        );
    }
}

/// Executes pending inline `<script>`s and timers inside connected child frames.
pub(super) fn run_frame_tasks(
    frames: &mut HashMap<NodeId, ChildFrame>,
    max_steps: usize,
) -> Result<usize, JsError> {
    let mut ran = 0_usize;
    for frame in frames.values_mut() {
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
        frame.runtime.run_timers();
        frame.runtime.run_microtasks();
    }
    Ok(ran)
}

/// Snapshots each live child frame document with its sandbox flags and URL.
pub(super) fn snapshot_frame_documents(
    frames: &HashMap<NodeId, ChildFrame>,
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
