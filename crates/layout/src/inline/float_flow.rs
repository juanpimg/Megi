//! Float placement and float-aware line breaking inside an inline formatting context
//! (CSS 2.2 §9.5).
//!
//! A float nested in a block container whose children are inline-level belongs to that
//! container's formatting context: its outer top is the top of the line box where it
//! appears, and the line boxes that intersect it are shortened (CSS 2.2 §9.5: "the line
//! boxes next to a float are shortened"). Lines below its bottom edge recover the full
//! content width.
//!
//! Deterministic approximations (documented per the repo's golden-fixture policy):
//!
//! * The line breaker consults the exclusions of the *current line top* before the line
//!   is formatted, so a line that intersects a float is shortened over its whole height
//!   even when the float ends in the middle of it. Browsers may widen such a line below
//!   the float's bottom edge; this engine keeps a single interval per line so line
//!   geometry stays integral and deterministic.
//! * A float met after some tokens on the current line is placed at the top of that line
//!   and the whole line is re-broken against the narrowed interval: content that
//!   preceded the float in the source also moves past it, which matches how browsers
//!   re-flow the line box around a float.
//! * Floats are placed with the same margin-box scan as block-level floats, so left and
//!   right floats stack horizontally; a float wider than the available interval is
//!   pushed below the earlier ones (`block::place_float`).
//! * `clear` on a float nested in an IFC is not honoured: the float is placed at the top
//!   of the line where it appears, like an un-cleared float. Block-level floats keep the
//!   existing `clear` handling in `block::core`.
use std::collections::VecDeque;

use super::*;
use crate::block::{
    AtomicInlineLayout, MAX_FLOATS_PER_CONTEXT, PlacedFloat, PositioningContext,
    float_exclusions_within, layout_atomic_inline, place_float,
};

/// Tracks the floats of one inline formatting context and answers the horizontal
/// interval available at a given vertical position.
pub(crate) struct FloatFlow<'a> {
    cb: Rect,
    definite_height: Option<f32>,
    pos: PositioningContext<'a>,
    measurer: &'a dyn TextMeasurer,
    floats: Vec<PlacedFloat>,
    placed: Vec<LayoutBox>,
    float_extent: Option<f32>,
    /// Bottom edge of the lowest float placed so far, in absolute coordinates.
    floats_bottom: f32,
}

impl<'a> FloatFlow<'a> {
    pub(crate) fn new(
        cb: Rect,
        definite_height: Option<f32>,
        measurer: &'a dyn TextMeasurer,
        pos: PositioningContext<'a>,
    ) -> Self {
        Self {
            cb,
            definite_height,
            pos,
            measurer,
            floats: Vec::new(),
            placed: Vec::new(),
            float_extent: None,
            floats_bottom: f32::NEG_INFINITY,
        }
    }

    /// Returns `(left, width)` of the interval available at the top of a line starting at
    /// absolute `y`, in absolute coordinates.
    pub(crate) fn available_interval(&self, y: f32) -> (f32, f32) {
        let (left, right) =
            float_exclusions_within(&self.floats, self.cb, y, self.floats_bottom, 0.0, 0.0);
        let left = self.cb.x + left;
        // `right` is an offset from the content-box right edge: a right float excludes
        // `right` pixels there.
        let right = self.cb.x + self.cb.width - right;
        (left, (right - left).max(0.0))
    }

    /// Places the next float of the inline stream at the top of the line being built.
    ///
    /// Returns the box back when the per-context float budget is exhausted: the caller
    /// falls back to laying it out as an atomic inline box, which is the same degradation
    /// the block-level path applies (issue #1417).
    fn place(&mut self, mut float: LayoutBox, line_y: f32) -> Result<(), Box<LayoutBox>> {
        if self.floats.len() >= MAX_FLOATS_PER_CONTEXT {
            // Boxed: `LayoutBox` is large and clippy::result_large_err flags by-value Err.
            return Err(Box::new(float));
        }
        let flow_offset = line_y - self.cb.y;
        let (placed, bottom) = place_float(
            &mut float,
            self.cb,
            self.definite_height,
            flow_offset,
            &self.floats,
            self.measurer,
            self.pos,
        );
        self.floats.push(placed);
        self.floats_bottom = self.floats_bottom.max(bottom);
        self.float_extent = Some(
            self.float_extent
                .unwrap_or(0.0)
                .max(placed.margin_box.y + placed.margin_box.height - self.cb.y),
        );
        self.placed.push(float);
        Ok(())
    }

    /// Consumes the flow, returning `(placed float boxes, float extent)` for the
    /// container's height calculation (CSS 2.2 §10.6.7).
    pub(crate) fn into_parts(self) -> (Vec<LayoutBox>, Option<f32>) {
        (self.placed, self.float_extent)
    }
}

/// One line produced by [`FloatLineBreaker`], with the interval it was broken against.
pub(crate) struct PendingLine {
    pub(crate) tokens: Vec<InlineToken>,
    pub(crate) justified: bool,
    /// Absolute x of the line's left edge (the content edge plus any left float).
    pub(crate) left: f32,
    /// Width of the interval the line was broken against.
    pub(crate) width: f32,
}

/// Greedy line breaker that interleaves float placement with line construction.
///
/// The plain [`break_into_lines`] pass is kept untouched for formatting contexts without
/// floats, so existing geometry is bit-identical; this breaker only runs when the token
/// stream contains at least one [`InlineToken::Float`].
pub(crate) struct FloatLineBreaker {
    tokens: VecDeque<InlineToken>,
    floats: VecDeque<LayoutBox>,
}

impl FloatLineBreaker {
    pub(crate) fn new(tokens: Vec<InlineToken>, floats: Vec<LayoutBox>) -> Self {
        Self {
            tokens: tokens.into(),
            floats: floats.into(),
        }
    }

    /// Builds the next line starting at absolute `line_y`, placing every float met in the
    /// stream so far at the top of that line.
    // The breaker needs the vertical position, the flow state, the text buffers and the
    // style inputs; grouping them in a struct would only move the argument list around.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn next_line(
        &mut self,
        line_y: f32,
        flow: &mut FloatFlow<'_>,
        text_pool: &mut String,
        styles: &[Arc<ComputedStyle>],
        container_width: f32,
        measurer: &dyn TextMeasurer,
    ) -> Option<PendingLine> {
        let (mut left, mut width) = flow.available_interval(line_y);
        let mut current: Vec<InlineToken> = Vec::new();
        let mut current_width = 0.0_f32;

        loop {
            let Some(token) = self.tokens.pop_front() else {
                if current.is_empty() {
                    return None;
                }
                return Some(PendingLine {
                    tokens: finalize_line(current),
                    justified: false,
                    left,
                    width,
                });
            };
            match token {
                InlineToken::Float => {
                    let Some(float) = self.floats.pop_front() else {
                        continue;
                    };
                    match flow.place(float, line_y) {
                        Ok(()) => {
                            let (new_left, new_width) = flow.available_interval(line_y);
                            left = new_left;
                            width = new_width;
                            if current_width > width
                                && let Some(line) = break_line_to_fit(
                                    &mut current,
                                    text_pool,
                                    styles,
                                    width,
                                    container_width,
                                    measurer,
                                )
                            {
                                self.restore(current);
                                return Some(PendingLine {
                                    tokens: line.tokens,
                                    justified: line.justified,
                                    left,
                                    width,
                                });
                            }
                        }
                        Err(float) => {
                            // Float budget exhausted: degrade to an in-flow atomic inline
                            // box (same fallback as the block-level float path).
                            let atomic: AtomicInlineLayout = layout_atomic_inline(
                                *float,
                                container_width,
                                flow.definite_height,
                                measurer,
                                flow.pos,
                            );
                            self.tokens.push_front(atomic_token(atomic));
                        }
                    }
                }
                InlineToken::ForcedBreak => {
                    return Some(PendingLine {
                        tokens: finalize_line(current),
                        justified: false,
                        left,
                        width,
                    });
                }
                token => {
                    current_width += token_advance(&token, styles, container_width);
                    current.push(token);
                    if current_width > width
                        && let Some(line) = break_line_to_fit(
                            &mut current,
                            text_pool,
                            styles,
                            width,
                            container_width,
                            measurer,
                        )
                    {
                        self.restore(current);
                        return Some(PendingLine {
                            tokens: line.tokens,
                            justified: line.justified,
                            left,
                            width,
                        });
                    }
                }
            }
        }
    }

    /// Pushes the tokens that did not fit the committed line back to the front of the
    /// stream, preserving their order.
    fn restore(&mut self, rest: Vec<InlineToken>) {
        for token in rest.into_iter().rev() {
            self.tokens.push_front(token);
        }
    }
}
