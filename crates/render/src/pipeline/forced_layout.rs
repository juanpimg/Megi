//! Forced synchronous layout for the measurement APIs (CSSOM View §3.3).
//!
//! `getBoundingClientRect`, `offsetWidth` and friends must answer from the tree as it is
//! *now*, including nodes a script inserted a moment ago in the same task. That is how
//! measurement-driven widgets work: DataTables clones its table, inserts the clone, measures
//! the clone and writes the resulting widths into a `<colgroup>`.
//!
//! The provider therefore receives the live document and re-runs the cascade plus layout
//! whenever the tree signature changed, caching one pass per signature so a burst of
//! measurements costs a single layout. Passes are budgeted: a measurement loop (or a resize
//! handler that writes styles from inside a read) must not turn scripting into unbounded
//! layout thrash, and when the budget is spent the last pre-script snapshot answers instead.

#![cfg(feature = "js")]

use std::collections::HashMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use megi_core::{Document, NodeId};

use super::state::style_dom_signature;
use super::styles::{collect_layout_rects, layout_snapshot, resolve_base_styles_with_state};
use crate::scripts::ScriptingHostContext;

/// One forced-layout pass: the tree signature it was computed from plus every rect in it.
pub(crate) type ForcedLayoutSnapshot = (u128, HashMap<NodeId, megi_js::host::LayoutRect>);

/// How many times one script phase may rebuild the layout for a measurement. Each pass is a
/// full cascade plus layout; real libraries need one or two, and the cap keeps a pathological
/// read/write loop bounded.
pub(crate) const MAX_PASSES: usize = 8;

/// Wall-clock ceiling for the forced passes of one script phase.
///
/// The pass count alone is not enough: a 246 000-box table (`iana.org/domains/root/db`) spends
/// ~330 ms per pass, so eight passes are still 2,6 s. Once the ceiling is reached the last
/// snapshot answers, which is what the module doc promises (#perf-audit).
pub(crate) const MAX_FORCED_LAYOUT_MS: u64 = 1500;

/// Installs the provider that answers geometry questions for `scripts`.
pub(crate) fn install(
    host: &mut ScriptingHostContext,
    styles: Arc<HashMap<NodeId, megi_css::ComputedStyle>>,
    pseudos: Option<Arc<megi_css::PseudoStyles>>,
    collection: Option<Arc<megi_css::StyleCollection>>,
    viewport: (f32, f32),
) {
    let layout_viewport = megi_layout::Rect::new(0.0, 0.0, viewport.0, viewport.1);
    let cache: Arc<Mutex<Option<ForcedLayoutSnapshot>>> = Arc::new(Mutex::new(None));
    let budget = Arc::new(AtomicUsize::new(MAX_PASSES));
    let spent = Arc::new(Mutex::new(std::time::Duration::ZERO));
    host.layout_lookup = Some(Arc::new(move |document: &Document, node_id| {
        // The budget check comes first: hashing the whole tree to decide whether the tree
        // changed costs O(nodes), and a large page measures thousands of times (#perf-audit).
        let remaining = budget.load(Ordering::Relaxed);
        let elapsed = *spent.lock().unwrap_or_else(|poison| poison.into_inner());
        let exhausted = remaining == 0 || elapsed.as_millis() as u64 >= MAX_FORCED_LAYOUT_MS;
        if exhausted {
            let slot = cache.lock().unwrap_or_else(|poison| poison.into_inner());
            return slot
                .as_ref()
                .and_then(|(_, rects)| rects.get(&node_id).copied());
        }
        let signature = style_dom_signature(document);
        let mut slot = cache.lock().unwrap_or_else(|poison| poison.into_inner());
        if let Some((cached, rects)) = slot.as_ref()
            && *cached == signature
        {
            return rects.get(&node_id).copied();
        }
        budget.store(remaining - 1, Ordering::Relaxed);
        let started = std::time::Instant::now();
        let layout_root = match collection.as_ref() {
            Some(collection) => {
                let (fresh, fresh_pseudos) = resolve_base_styles_with_state(
                    document,
                    collection,
                    megi_css::StateContext::new(),
                    viewport,
                );
                layout_snapshot(document, &fresh, &fresh_pseudos, layout_viewport)
            }
            None => {
                let empty_pseudos = megi_css::PseudoStyles::new();
                let pseudos_ref = pseudos.as_deref().unwrap_or(&empty_pseudos);
                layout_snapshot(document, &styles, pseudos_ref, layout_viewport)
            }
        };
        *spent.lock().unwrap_or_else(|poison| poison.into_inner()) += started.elapsed();
        let mut rects = HashMap::new();
        if let Some(layout_root) = layout_root {
            collect_layout_rects(&layout_root, &mut rects);
        }
        let answer = rects.get(&node_id).copied();
        *slot = Some((signature, rects));
        answer
    }));
}
