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
use super::styles::{
    collect_layout_rects, layout_snapshot_with_sizes, resolve_base_styles_with_state,
};
use crate::scripts::{LazyStyleSnapshot, ScriptingHostContext};

/// Order-independent fingerprint of the shared intrinsic-size map.
///
/// Mixed into the cache key so an image discovered after a pass invalidates the rects; a
/// burst of measurements still pays one layout per `(tree, sizes)` pair.
fn sizes_signature(sizes: &HashMap<NodeId, (f32, f32)>) -> u128 {
    let mut signature = 0u128;
    for (&node, &(width, height)) in sizes {
        let mut item = 0xcbf2_9ce4_8422_2325_9e37_79b9_7f4a_7c15u128;
        for bytes in [
            node.get().to_le_bytes(),
            width.to_bits().to_le_bytes(),
            height.to_bits().to_le_bytes(),
        ] {
            for byte in bytes {
                item ^= u128::from(byte).wrapping_add(0x55);
                item = item.wrapping_mul(0x0100_0000_01b3);
            }
        }
        signature ^= item;
    }
    signature
}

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

/// Completes when the background image-size probe has published its sizes.
///
/// The probe runs concurrently with script loading; scripts start immediately and
/// only wait here if they actually ask for geometry (`getBoundingClientRect`,
/// offsets, ...). A script that never queries layout never pays the probe latency.
pub(crate) struct ImageProbeGate {
    done: Mutex<bool>,
    ready: std::sync::Condvar,
}

impl ImageProbeGate {
    pub(crate) fn new() -> Self {
        Self {
            done: Mutex::new(false),
            ready: std::sync::Condvar::new(),
        }
    }

    fn finish(&self) {
        let mut done = self
            .done
            .lock()
            .unwrap_or_else(|poison| poison.into_inner());
        if !*done {
            *done = true;
            self.ready.notify_all();
        }
    }

    /// Signals the gate even if the probe thread panics.
    pub(crate) fn finish_guard(self: &Arc<Self>) -> ImageProbeFinishGuard {
        ImageProbeFinishGuard(Arc::clone(self))
    }

    fn wait(&self) {
        let mut done = self
            .done
            .lock()
            .unwrap_or_else(|poison| poison.into_inner());
        while !*done {
            done = self
                .ready
                .wait(done)
                .unwrap_or_else(|poison| poison.into_inner());
        }
    }
}

pub(crate) struct ImageProbeFinishGuard(Arc<ImageProbeGate>);

impl Drop for ImageProbeFinishGuard {
    fn drop(&mut self) {
        self.0.finish();
    }
}

/// Installs the provider that answers geometry questions for `scripts`.
///
/// `lazy_styles` is only used when no stylesheet collection is available; with a
/// collection the provider re-resolves the live tree, and the pre-script cascade
/// stays untouched until a script actually asks for styles or geometry.
pub(crate) fn install(
    host: &mut ScriptingHostContext,
    lazy_styles: Option<Arc<dyn LazyStyleSnapshot>>,
    collection: Option<Arc<megi_css::StyleCollection>>,
    viewport: (f32, f32),
    image_sizes: Arc<Mutex<HashMap<NodeId, (f32, f32)>>>,
    probe_gate: Arc<ImageProbeGate>,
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
        // The probe runs in parallel with script execution. Only a geometry query waits
        // for it; a script that never asks for layout never pays its latency.
        probe_gate.wait();
        // Clone the small size map out of the lock: layout must not hold the mutex while it
        // walks the tree, and the resource stage may update the shared map later in the frame.
        let sizes = image_sizes
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
            .clone();
        let signature = style_dom_signature(document) ^ sizes_signature(&sizes);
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
                layout_snapshot_with_sizes(
                    document,
                    &fresh,
                    &fresh_pseudos,
                    layout_viewport,
                    &sizes,
                )
            }
            None => {
                let lazy = lazy_styles.as_ref()?;
                let styles = lazy.styles();
                let pseudos = lazy.pseudos();
                layout_snapshot_with_sizes(document, &styles, &pseudos, layout_viewport, &sizes)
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

#[cfg(test)]
mod probe_gate_tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn probe_gate_blocks_until_the_guard_finishes() {
        let gate = Arc::new(ImageProbeGate::new());
        let (tx, rx) = std::sync::mpsc::channel();
        let waiter = Arc::clone(&gate);
        let handle = std::thread::spawn(move || {
            waiter.wait();
            let _ = tx.send(());
        });
        assert!(
            rx.recv_timeout(Duration::from_millis(50)).is_err(),
            "geometry must wait while the probe is running"
        );
        drop(gate.finish_guard());
        assert!(
            rx.recv_timeout(Duration::from_secs(1)).is_ok(),
            "finishing the probe must release waiting geometry"
        );
        handle.join().expect("waiter");
    }
}
