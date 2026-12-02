//! WHATWG HTML §4.12.1 «prepare the script element», insertion side.
//!
//! The parser runs the `<script>` elements it parses, but a `<script>` *created by script*
//! is only run when it becomes connected and is not flagged as already started. The fetch
//! and the evaluation need the loader and the realm budget, which live in the host, so this
//! module only records the request on [`crate::host::PendingScript`]; the host drains it
//! after the current turn and calls back into the realm.
//!
//! `nomodule` scripts are skipped because this engine always evaluates module scripts
//! (WHATWG HTML §4.12.1 step 9: the attribute is only honoured by engines that support
//! `type="module"`).

use super::*;
use crate::host::PendingScript;

/// Records every not-yet-started `<script>` in the subtree rooted at `root` (inclusive).
///
/// Called from the insertion steps, after the subtree became connected: a detached
/// `<script>` must not run, and re-inserting one must not run it again.
pub(crate) fn enqueue_inserted_scripts(context: &mut Context, root: NodeId, connected: bool) {
    if !connected {
        return;
    }
    let candidates = with_context_host(context, |host| {
        let mut candidates = Vec::new();
        for node in host.document.descendants_inclusive(root) {
            if host.started_scripts.contains(&node) {
                continue;
            }
            let Some(element) = host.document.node(node).as_element() else {
                continue;
            };
            if !element.local_name.eq_ignore_ascii_case("script") {
                continue;
            }
            if element.has_attribute("nomodule") {
                // WHATWG HTML §4.12.1: `nomodule` marks a fallback for engines without
                // module support, and this one has it, so the element never runs.
                host.started_scripts.insert(node);
                continue;
            }
            candidates.push(node);
        }
        candidates
    })
    .unwrap_or_default();

    for node in candidates {
        let request = with_context_host(context, |host| {
            let element = host.document.node(node).as_element()?;
            let src = element
                .get_attribute("src")
                .map(str::trim)
                .filter(|src| !src.is_empty())
                .map(str::to_owned);
            let is_module = element
                .get_attribute("type")
                .is_some_and(|value| value.eq_ignore_ascii_case("module"));
            let integrity = element
                .get_attribute("integrity")
                .map(str::trim)
                .filter(|value| !value.is_empty())
                .map(str::to_owned);
            let text = if src.is_some() {
                String::new()
            } else {
                host.document.text_content(node)
            };
            if src.is_none() && text.trim().is_empty() {
                return None;
            }
            host.started_scripts.insert(node);
            Some(PendingScript {
                node,
                src,
                text,
                is_module,
                integrity,
            })
        })
        .flatten();
        if let Some(request) = request {
            let _ = with_context_host(context, |host| host.pending_scripts.push(request));
        }
    }
}
