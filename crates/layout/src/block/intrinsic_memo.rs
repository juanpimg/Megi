//! Per-layout-pass memo for intrinsic width measurements (CSS Sizing 3 §5).
//!
//! Intrinsic sizing is a repeated probe: a flex container asks each item for its
//! max-content width, then again for its min-content width, then the item's own
//! layout asks its children once more. Every probe walks the whole subtree and
//! measures its text. The memo remembers a subtree's local `(minimum, maximum)`
//! contribution for one layout pass so the second probe is a lookup.
//!
//! The memo is owned by the layout pass (carried in [`PositioningContext`]) and
//! dropped with it: nothing survives to the next pass, so a mutated box tree can
//! never be answered from a previous pass. Entries are keyed by the box identity
//! *and* every input a measurement observed that can vary within a pass:
//!
//! * the available width (percentage margins/paddings, `min/max-width`, gaps and
//!   replaced-element ratios all resolve against it);
//! * a cheap witness of the box itself (shared style, child count, box kind,
//!   float flag, intrinsic replaced size, text hash) so an entry recorded before
//!   a mutation of that box is not reused after it.
//!
//! Mutations of *descendants* cannot be witnessed cheaply, so the pass clears
//! the memo at the points where layout restructures the tree (IFC token
//! collection, float demotion). With `MEGI_INTRINSIC_MEMO_VERIFY` set (debug
//! builds) every hit is re-measured cold and asserted equal, in the style of
//! Ladybird's `run_repeatability`.
//!
//! [`PositioningContext`]: crate::block::PositioningContext

use std::collections::HashMap;
use std::hash::Hash;
use std::sync::Mutex;
use std::sync::PoisonError;
use std::sync::atomic::{AtomicUsize, Ordering};

use crate::box_tree::{BoxType, LayoutBox};

/// Distinct available widths remembered per box (CSS Sizing 3 §5 probes each
/// box a handful of times: min-content, max-content, fit-content).
const MAX_ENTRIES_PER_BOX: usize = 4;

/// Hard cap on entries for one pass, so a hostile document cannot grow the memo
/// without bound. Past the cap probes simply measure cold.
const MAX_ENTRIES: usize = 1 << 17;

/// Per-layout-pass cache of intrinsic width contributions.
pub(crate) struct IntrinsicMemo {
    state: Mutex<MemoState>,
    /// Depth of verification re-measurements in flight. While non-zero, probes
    /// bypass the memo so the re-measurement is genuinely cold.
    cold: AtomicUsize,
    /// Re-measure every hit cold and assert equality (debug builds only).
    verify: bool,
}

impl IntrinsicMemo {
    /// Creates an empty memo for one layout pass, honouring
    /// `MEGI_INTRINSIC_MEMO_VERIFY` in debug builds.
    pub(crate) fn new() -> Self {
        let verify =
            cfg!(debug_assertions) && std::env::var_os("MEGI_INTRINSIC_MEMO_VERIFY").is_some();
        Self::with_verify_flag(verify)
    }

    /// Creates an empty memo that verifies every hit against a cold measurement.
    #[cfg(test)]
    pub(crate) fn with_verification() -> Self {
        Self::with_verify_flag(true)
    }

    fn with_verify_flag(verify: bool) -> Self {
        Self {
            state: Mutex::new(MemoState::default()),
            cold: AtomicUsize::new(0),
            verify,
        }
    }

    /// Drops every entry. Called when layout restructures the box tree, because
    /// a cached aggregate may have read the old structure.
    pub(crate) fn clear(&self) {
        let mut state = self.lock();
        state.entries.clear();
        state.per_box.clear();
    }

    /// Returns the local `(minimum, maximum)` contribution of `layout_box` at
    /// `available_width`, measuring with `measure` on a miss.
    ///
    /// A hit is only served when the stored witness still describes the box, so
    /// an entry recorded before a mutation of that box is re-measured.
    pub(crate) fn measure(
        &self,
        layout_box: &LayoutBox,
        available_width: f32,
        measure: impl FnOnce() -> (f32, f32),
    ) -> (f32, f32) {
        if self.cold.load(Ordering::Relaxed) > 0 {
            return measure();
        }
        let key = ProbeKey {
            box_id: layout_box as *const LayoutBox as usize,
            available_width: width_key(available_width),
        };
        let witness = Witness::of(layout_box);
        let cached =
            self.lock().entries.get(&key).and_then(|entry| {
                (entry.witness == witness).then_some((entry.minimum, entry.maximum))
            });
        if let Some(cached) = cached {
            if self.verify {
                self.cold.fetch_add(1, Ordering::Relaxed);
                let fresh = measure();
                self.cold.fetch_sub(1, Ordering::Relaxed);
                assert_eq!(
                    cached, fresh,
                    "intrinsic memo returned a stale contribution for box {key:?}"
                );
            }
            return cached;
        }
        let fresh = measure();
        let mut state = self.lock();
        if state.entries.len() < MAX_ENTRIES {
            if let Some(entry) = state.entries.get_mut(&key) {
                *entry = Entry::new(witness, fresh);
            } else {
                let count = state.per_box.entry(key.box_id).or_insert(0);
                if *count < MAX_ENTRIES_PER_BOX {
                    *count += 1;
                    state.entries.insert(key, Entry::new(witness, fresh));
                }
            }
        }
        fresh
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, MemoState> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl std::fmt::Debug for IntrinsicMemo {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("IntrinsicMemo")
            .finish_non_exhaustive()
    }
}

/// Normalizes `-0.0` to `+0.0` so both spellings share one key.
fn width_key(width: f32) -> u32 {
    if width == 0.0 {
        0.0_f32.to_bits()
    } else {
        width.to_bits()
    }
}

#[derive(Default)]
struct MemoState {
    entries: HashMap<ProbeKey, Entry>,
    /// Entries stored per box, enforcing [`MAX_ENTRIES_PER_BOX`].
    per_box: HashMap<usize, usize>,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
struct ProbeKey {
    /// Address of the measured [`LayoutBox`]; boxes live in the pass-owned tree.
    box_id: usize,
    /// `available_width` bits.
    available_width: u32,
}

#[derive(Clone, Copy)]
struct Entry {
    witness: Witness,
    minimum: f32,
    maximum: f32,
}

impl Entry {
    fn new(witness: Witness, (minimum, maximum): (f32, f32)) -> Self {
        Self {
            witness,
            minimum,
            maximum,
        }
    }
}

/// Cheap summary of the inputs a measurement reads from one box.
///
/// Two boxes with the same witness are interchangeable for intrinsic sizing as
/// far as this box itself is concerned; descendant changes are handled by
/// clearing the memo when layout restructures the tree.
#[derive(Clone, Copy, PartialEq, Eq)]
struct Witness {
    /// Address of the shared `ComputedStyle`, `0` when the box has none.
    style: usize,
    children: usize,
    tag: std::mem::Discriminant<BoxType>,
    is_float: bool,
    /// Bits of the replaced element's intrinsic size, `(0, 0)` when absent.
    intrinsic_size: (u32, u32),
    /// Hash of a text box's content, `0` for every other box.
    text: u64,
}

/// Fast 64-bit hash of a text box's content for the witness (FxHash-style
/// rotate-xor-multiply over 8-byte chunks, with the byte length folded in
/// via the chunk remainder per byte). The witness only ever needs a cheap
/// fingerprint of the full text — the previous SipHash over the string
/// cost a few ms per layout pass across the table probes — and this keeps
/// the same 64-bit witness semantics at a fraction of the cycles.
fn witness_text_hash(text: &str) -> u64 {
    const K: u64 = 0x517c_c1b7_2722_0a95;
    let bytes = text.as_bytes();
    let mut hash = 0u64;
    let (chunks, remainder) = bytes.as_chunks::<8>();
    for chunk in chunks {
        let word = u64::from_le_bytes(*chunk);
        hash = (hash.rotate_left(5) ^ word).wrapping_mul(K);
    }
    for &byte in remainder {
        hash = (hash.rotate_left(5) ^ u64::from(byte)).wrapping_mul(K);
    }
    hash
}

impl Witness {
    fn of(layout_box: &LayoutBox) -> Self {
        let text = match &layout_box.box_type {
            BoxType::TextNode(text) => witness_text_hash(text),
            _ => 0,
        };
        Self {
            style: layout_box
                .style
                .as_ref()
                .map_or(0, |style| std::sync::Arc::as_ptr(style) as usize),
            children: layout_box.children.len(),
            tag: std::mem::discriminant(&layout_box.box_type),
            is_float: layout_box.is_float,
            intrinsic_size: layout_box.intrinsic_size.map_or((0, 0), |(width, height)| {
                (width.to_bits(), height.to_bits())
            }),
            text,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::block::intrinsic_content_widths;
    use crate::box_tree::{BoxType, LayoutBox};
    use crate::inline::{FontMetrics, TextMeasurer};
    use megi_css::ComputedStyle;
    use std::sync::atomic::{AtomicUsize, Ordering};

    /// Counts every text measurement so a test can observe memo hits.
    struct CountingMeasurer {
        calls: AtomicUsize,
    }

    impl CountingMeasurer {
        fn new() -> Self {
            Self {
                calls: AtomicUsize::new(0),
            }
        }

        fn calls(&self) -> usize {
            self.calls.load(Ordering::Relaxed)
        }
    }

    impl TextMeasurer for CountingMeasurer {
        fn measure_text(&self, text: &str, _font_family: &str, font_size: f32) -> f32 {
            self.calls.fetch_add(1, Ordering::Relaxed);
            text.chars().count() as f32 * font_size * 0.5
        }

        fn font_metrics(
            &self,
            _font_family: &str,
            font_size: f32,
            line_height: Option<f32>,
        ) -> FontMetrics {
            FontMetrics::new(font_size, line_height)
        }
    }

    fn text_box(content: &str) -> LayoutBox {
        LayoutBox::new(
            BoxType::TextNode(content.to_owned()),
            Some(ComputedStyle::initial()),
        )
    }

    fn block(children: Vec<LayoutBox>) -> LayoutBox {
        let mut node = LayoutBox::new(BoxType::AnonymousBlock, Some(ComputedStyle::initial()));
        node.children = children;
        node
    }

    /// Nested shrink-to-fit shape: block > block > text.
    fn nested_tree() -> LayoutBox {
        block(vec![block(vec![text_box("hello world")])])
    }

    #[test]
    fn repeated_probe_of_the_same_subtree_is_answered_by_the_memo() {
        let measurer = CountingMeasurer::new();
        let tree = nested_tree();
        let memo = IntrinsicMemo::with_verify_flag(false);
        let first = intrinsic_content_widths(&tree, 320.0, &measurer, &memo);
        let calls_after_first = measurer.calls();
        assert!(calls_after_first > 0, "the first probe must measure");
        let second = intrinsic_content_widths(&tree, 320.0, &measurer, &memo);
        assert_eq!(second, first, "a memo hit must return identical widths");
        assert_eq!(
            measurer.calls(),
            calls_after_first,
            "a repeated probe at the same available width must not measure again"
        );
    }

    #[test]
    fn a_probe_at_a_different_available_width_is_not_answered_by_the_memo() {
        let measurer = CountingMeasurer::new();
        // A percentage padding makes the contribution depend on the width.
        let mut inner = block(vec![text_box("hello world")]);
        if let Some(style) = inner.style.as_mut() {
            let mut style = (**style).clone();
            style.padding.left = megi_css::Length::Percent(10.0);
            inner.style = Some(std::sync::Arc::new(style));
        }
        let tree = block(vec![inner]);
        let memo = IntrinsicMemo::with_verify_flag(false);
        let first = intrinsic_content_widths(&tree, 320.0, &measurer, &memo);
        let calls_after_first = measurer.calls();
        let second = intrinsic_content_widths(&tree, 100.0, &measurer, &memo);
        assert_ne!(
            second, first,
            "percentages resolve against the available width, so the result must differ"
        );
        assert!(
            measurer.calls() > calls_after_first,
            "a different available width must be measured, not served from the memo"
        );
    }

    #[test]
    fn clearing_the_memo_forces_a_cold_measurement() {
        let measurer = CountingMeasurer::new();
        let tree = nested_tree();
        let memo = IntrinsicMemo::with_verify_flag(false);
        intrinsic_content_widths(&tree, 320.0, &measurer, &memo);
        let calls_after_first = measurer.calls();
        memo.clear();
        intrinsic_content_widths(&tree, 320.0, &measurer, &memo);
        assert!(
            measurer.calls() > calls_after_first,
            "after a structural mutation the memo must not answer from stale entries"
        );
    }

    #[test]
    fn verification_mode_re_measures_cold_and_agrees() {
        let measurer = CountingMeasurer::new();
        let tree = nested_tree();
        let memo = IntrinsicMemo::with_verification();
        let first = intrinsic_content_widths(&tree, 320.0, &measurer, &memo);
        // The second probe hits the memo and, in verification mode, re-measures
        // the same subtree cold and asserts that both results are equal.
        let second = intrinsic_content_widths(&tree, 320.0, &measurer, &memo);
        assert_eq!(second, first);
    }
}
