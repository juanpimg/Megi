//! Viewport-first ranking for the `<img>` budget.
//!
//! [`ImageLimits::max_images`](super::ImageLimits) bounds how many image references a page
//! may load, so a page that declares more has to lose some of them. Document order is a bad
//! tie-breaker for that choice: a hero image can sit behind a long offscreen list, a fixed
//! header can be the last child of `<body>`, and flex/grid reordering (CSS 2.2 §9.5.1,
//! CSS Grid 1 §7.3 `order`) puts boxes on screen in an order the parser never saw. What the
//! budget must buy is the pixels the reader can actually look at, which is what a browser
//! does when it decides which `loading="lazy"` images to fetch from their distance to the
//! viewport (WHATWG HTML §4.8.4.3.6, "distance from the viewport").
//!
//! So a candidate is ranked by the distance between its laid-out box and the viewport
//! (CSS 2.2 §9.9): intersecting boxes first, then the nearest ones. The distance is the
//! straight-line gap between the two rectangles, which mirrors the viewport-expanded band
//! a browser uses to decide what to fetch around the reader (WHATWG HTML §4.8.4.3.6 expands
//! the rectangle in every direction, so no axis is privileged). The ranking is a total
//! order — document order breaks every remaining tie — which keeps the loaded set
//! deterministic for a given document and viewport.

use std::collections::{HashMap, HashSet};

use megi_core::NodeId;
use megi_layout::{LayoutBox, Rect};

/// Where an image candidate stands relative to the viewport. Lower sorts first.
///
/// `class` is `0` for a box that intersects the viewport, `1` for a box laid out outside it
/// and `2` for a candidate without a box (`display: none`, detached subtree, or a document
/// too large for the geometry pass). Then comes the gap in whole CSS pixels, and finally
/// the document index, so no two candidates ever compare equal.
pub(crate) type RankKey = (u8, u32, u32);

/// Ranks one candidate by the distance from `rect` to `viewport`.
///
/// `doc_index` is appended as the final tie-break, which makes the key a total order and
/// therefore the sorted selection independent of the sort implementation.
pub(crate) fn rank(doc_index: u32, rect: Option<Rect>, viewport: Rect) -> RankKey {
    let Some(rect) = rect else {
        return (2, 0, doc_index);
    };
    let dy = axis_distance(
        rect.y,
        rect.y + rect.height,
        viewport.y,
        viewport.y + viewport.height,
    );
    let dx = axis_distance(
        rect.x,
        rect.x + rect.width,
        viewport.x,
        viewport.x + viewport.width,
    );
    let class = u8::from(dy > 0.0 || dx > 0.0);
    (class, pixels(dy.hypot(dx)), doc_index)
}

/// Distance between a `[start, end]` interval and another one, `0` when they overlap.
fn axis_distance(start: f32, end: f32, view_start: f32, view_end: f32) -> f32 {
    if !start.is_finite() || !end.is_finite() {
        return f32::MAX;
    }
    if end < view_start {
        view_start - end
    } else if start > view_end {
        start - view_end
    } else {
        0.0
    }
}

/// Quantises a pixel distance for the rank key. Non-finite geometry sorts last.
fn pixels(distance: f32) -> u32 {
    if !distance.is_finite() {
        return u32::MAX;
    }
    distance.ceil().clamp(0.0, u32::MAX as f32) as u32
}

/// Width of the band around the viewport in which an `<img>` is decoded, in screens.
///
/// A browser decides which lazy images to fetch by their distance from the viewport
/// (WHATWG HTML §4.8.4.3.6). Implementations pick a scroll margin of roughly one screen so
/// a flick of the wheel does not expose a placeholder; two screens is the conservative end
/// of that range, and it is measured on the viewport height, which is the axis the reader
/// scrolls. Everything past it keeps the documented placeholder and is not fetched.
pub const IMAGE_BAND_SCREENS: f32 = 2.0;

/// Band width in CSS pixels for `viewport`: [`IMAGE_BAND_SCREENS`] screens on every side.
pub(crate) fn band_margin(viewport: Rect) -> f32 {
    IMAGE_BAND_SCREENS * viewport.height
}

/// Whether `rect` reaches into the band `margin` CSS pixels wide around `viewport`.
///
/// This is the same axis geometry [`rank`] uses: a box is inside the band when it is no more
/// than `margin` away from the viewport on either axis, so the band grows in every direction
/// like the rectangle WHATWG HTML §4.8.4.3.6 expands. A candidate without a box, or with
/// non-finite geometry, is always inside — nothing proves it offscreen, and dropping a
/// reference the geometry pass could not measure would show a placeholder the reader can see.
pub(crate) fn within_band(rect: Option<Rect>, viewport: Rect, margin: f32) -> bool {
    let Some(rect) = rect else {
        return true;
    };
    let measurable = [rect.x, rect.y, rect.width, rect.height, margin]
        .iter()
        .all(|value| value.is_finite());
    if !measurable || margin < 0.0 {
        return true;
    }
    let dx = axis_distance(
        rect.x,
        rect.x + rect.width,
        viewport.x - margin,
        viewport.x + viewport.width + margin,
    );
    let dy = axis_distance(
        rect.y,
        rect.y + rect.height,
        viewport.y - margin,
        viewport.y + viewport.height + margin,
    );
    dx == 0.0 && dy == 0.0
}

/// Collects the content rect of every laid-out box whose node is in `wanted`.
///
/// The walk is iterative and bounded by the box tree the caller already holds; boxes with
/// no `NodeId` (anonymous blocks, line boxes, text fragments) are skipped. A `<img>` that
/// appears more than once keeps its first box, which is the one paint draws.
pub(crate) fn laid_out_rects(root: &LayoutBox, wanted: &HashSet<NodeId>) -> HashMap<NodeId, Rect> {
    let mut rects = HashMap::with_capacity(wanted.len());
    let mut stack = vec![root];
    while let Some(layout_box) = stack.pop() {
        if let Some(node) = layout_box.node_id()
            && wanted.contains(&node)
        {
            rects.entry(node).or_insert(layout_box.dimensions.content);
        }
        for child in &layout_box.children {
            stack.push(child);
        }
    }
    rects
}

#[cfg(test)]
mod tests {
    use super::*;

    fn viewport() -> Rect {
        Rect::new(0.0, 0.0, 800.0, 600.0)
    }

    #[test]
    fn intersecting_box_outranks_every_box_outside_the_viewport() {
        let inside = rank(7, Some(Rect::new(10.0, 10.0, 40.0, 40.0)), viewport());
        let below = rank(0, Some(Rect::new(0.0, 2000.0, 40.0, 40.0)), viewport());
        let above = rank(1, Some(Rect::new(0.0, -200.0, 40.0, 40.0)), viewport());
        assert_eq!(inside.0, 0);
        assert!(inside < below, "{inside:?} < {below:?}");
        assert!(inside < above, "{inside:?} < {above:?}");
    }

    #[test]
    fn nearest_boxes_rank_before_far_ones_on_the_scroll_axis() {
        let near = rank(5, Some(Rect::new(0.0, 640.0, 40.0, 40.0)), viewport());
        let far = rank(0, Some(Rect::new(0.0, 9000.0, 40.0, 40.0)), viewport());
        assert!(near < far, "{near:?} < {far:?}");
        // 640 is 40px below the viewport bottom (600).
        assert_eq!(near, (1, 40, 5));
    }

    #[test]
    fn equally_long_gaps_on_either_axis_rank_alike() {
        // 300px below and 300px to the right are the same distance from the reader; the
        // document index decides, so neither axis is privileged (WHATWG HTML §4.8.4.3.6
        // expands the viewport rectangle in every direction).
        let below = rank(0, Some(Rect::new(0.0, 900.0, 10.0, 10.0)), viewport());
        let right = rank(1, Some(Rect::new(1100.0, 0.0, 10.0, 10.0)), viewport());
        assert_eq!(below.1, right.1);
        assert!(below < right, "{below:?} < {right:?}");
        // A nearer box always wins over a farther one, whichever axis separates them.
        let near_below = rank(9, Some(Rect::new(0.0, 700.0, 10.0, 10.0)), viewport());
        assert!(near_below < right, "{near_below:?} < {right:?}");
    }

    #[test]
    fn candidates_without_a_box_rank_last_and_keep_document_order() {
        let laid_out = rank(9, Some(Rect::new(0.0, 5000.0, 40.0, 40.0)), viewport());
        let first_hidden = rank(0, None, viewport());
        let second_hidden = rank(1, None, viewport());
        assert!(laid_out < first_hidden, "{laid_out:?} < {first_hidden:?}");
        assert!(first_hidden < second_hidden);
    }

    #[test]
    fn non_finite_geometry_cannot_win_the_ranking() {
        let inside = rank(0, Some(Rect::new(0.0, 0.0, 10.0, 10.0)), viewport());
        let broken = rank(0, Some(Rect::new(f32::NAN, 0.0, 10.0, 10.0)), viewport());
        assert!(inside < broken, "{inside:?} < {broken:?}");
    }
    #[test]
    fn band_keeps_the_references_a_reader_can_scroll_into() {
        let margin = band_margin(viewport());
        assert_eq!(margin, 1200.0, "two 600px screens bound the band");
        assert!(within_band(
            Some(Rect::new(0.0, 10.0, 40.0, 40.0)),
            viewport(),
            margin
        ));
        assert!(
            within_band(Some(Rect::new(0.0, 700.0, 40.0, 40.0)), viewport(), margin),
            "one screen below the viewport is one wheel flick away"
        );
        assert!(within_band(
            Some(Rect::new(0.0, -1000.0, 40.0, 40.0)),
            viewport(),
            margin
        ));
        assert!(
            !within_band(Some(Rect::new(0.0, 4000.0, 40.0, 40.0)), viewport(), margin),
            "4000px below a 600px viewport is past the 1200px band"
        );
        assert!(!within_band(
            Some(Rect::new(0.0, -1300.0, 40.0, 40.0)),
            viewport(),
            margin
        ));
        assert!(
            within_band(
                Some(Rect::new(1900.0, 10.0, 40.0, 40.0)),
                viewport(),
                margin
            ),
            "the band grows horizontally too (WHATWG HTML §4.8.4.3.6)"
        );
        assert!(!within_band(
            Some(Rect::new(2100.0, 10.0, 40.0, 40.0)),
            viewport(),
            margin
        ));
    }

    #[test]
    fn unmeasurable_candidates_stay_inside_the_band() {
        let margin = band_margin(viewport());
        assert!(
            within_band(None, viewport(), margin),
            "no box means nothing proved it offscreen"
        );
        assert!(within_band(
            Some(Rect::new(f32::NAN, 0.0, 1.0, 1.0)),
            viewport(),
            margin
        ));
        assert!(within_band(
            Some(Rect::new(0.0, 0.0, f32::INFINITY, 1.0)),
            viewport(),
            margin
        ));
    }
}
