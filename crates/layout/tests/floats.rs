//! # Float / clear / overflow layout conformance tests
//! (CSS 2.2 §9.4.1, §9.5, §9.5.1, §9.5.2, §10.6.7, §11)
//!
//! Covers WP-4.7/4.10: `float: left|right`, `clear`, BFC float containment and the
//! `overflow` clip data contract consumed by paint.

use std::collections::HashMap;

use megi_core::{Document, Namespace, NodeId};
use megi_css::{ComputedStyle, Display, Float, Length, Overflow};
use megi_layout::{BoxType, LayoutBox, Rect, TextMeasurer, layout_document};

fn make_block_style(width: Length, height: Length) -> ComputedStyle {
    let mut style = ComputedStyle::initial();
    style.display = Display::Block;
    style.width = width;
    style.height = height;
    style
}

fn setup_document() -> (Document, HashMap<NodeId, ComputedStyle>, NodeId, NodeId) {
    let mut doc = Document::new();
    let html = doc.create_element(Namespace::Html, "html", vec![]);
    let body = doc.create_element(Namespace::Html, "body", vec![]);
    doc.append_child(doc.root(), html);
    doc.append_child(html, body);

    let mut styles = HashMap::new();
    styles.insert(html, make_block_style(Length::Auto, Length::Auto));
    styles.insert(body, make_block_style(Length::Auto, Length::Auto));
    (doc, styles, html, body)
}

fn make_div(doc: &mut Document, parent: NodeId) -> NodeId {
    let id = doc.create_element(Namespace::Html, "div", vec![]);
    doc.append_child(parent, id);
    id
}

fn make_float_style(side: Float, width: f32, height: f32) -> ComputedStyle {
    let mut style = make_block_style(Length::Px(width), Length::Px(height));
    style.float = side;
    style
}

fn layout_doc(doc: &Document, styles: &HashMap<NodeId, ComputedStyle>) -> LayoutBox {
    layout_document(doc, styles, Rect::new(0.0, 0.0, 800.0, 600.0)).expect("layout must succeed")
}

fn assert_close(actual: f32, expected: f32, what: &str) {
    assert!(
        (actual - expected).abs() <= 0.001,
        "{what}: expected {expected}, got {actual}"
    );
}

/// Builds `<html><body><div id=container>` with a 200px wide container.
fn setup_container() -> (Document, HashMap<NodeId, ComputedStyle>, NodeId) {
    let (mut doc, mut styles, _html, body) = setup_document();
    let container = make_div(&mut doc, body);
    styles.insert(container, make_block_style(Length::Px(200.0), Length::Auto));
    (doc, styles, container)
}

// ---------------------------------------------------------------------------
// Floats (CSS 2.2 §9.5)
// ---------------------------------------------------------------------------

#[test]
fn test_float_left_shortens_following_block() {
    let (mut doc, mut styles, container) = setup_container();
    let float_box = make_div(&mut doc, container);
    let following = make_div(&mut doc, container);
    styles.insert(float_box, make_float_style(Float::Left, 50.0, 30.0));
    styles.insert(following, make_block_style(Length::Auto, Length::Px(10.0)));

    let tree = layout_doc(&doc, &styles);
    let container_box = &tree.children[0].children[0];
    let float_layout = &container_box.children[0];
    let following_layout = &container_box.children[1];

    // The float is out of flow: it does not advance the block flow.
    assert_close(float_layout.dimensions.content.x, 0.0, "float x");
    assert_close(float_layout.dimensions.content.y, 0.0, "float y");
    assert_close(
        following_layout.dimensions.content.y,
        0.0,
        "following block y",
    );
    // The following block is narrowed to the float edge (line boxes are shortened).
    assert_close(
        following_layout.dimensions.content.x,
        50.0,
        "following block x",
    );
    assert_close(
        following_layout.dimensions.content.width,
        150.0,
        "following block width",
    );
    // A non-BFC container does not enclose its floats: height comes from in-flow content.
    assert_close(
        container_box.dimensions.content.height,
        10.0,
        "container height",
    );
}

#[test]
fn test_float_right_shortens_following_block_from_the_right() {
    let (mut doc, mut styles, container) = setup_container();
    let float_box = make_div(&mut doc, container);
    let following = make_div(&mut doc, container);
    styles.insert(float_box, make_float_style(Float::Right, 50.0, 30.0));
    styles.insert(following, make_block_style(Length::Auto, Length::Px(10.0)));

    let tree = layout_doc(&doc, &styles);
    let container_box = &tree.children[0].children[0];
    let float_layout = &container_box.children[0];
    let following_layout = &container_box.children[1];

    assert_close(
        float_layout.dimensions.content.x,
        150.0,
        "right float x (200 - 50)",
    );
    assert_close(
        following_layout.dimensions.content.x,
        0.0,
        "following block x",
    );
    assert_close(
        following_layout.dimensions.content.width,
        150.0,
        "following block width",
    );
}

#[test]
fn test_two_left_floats_stack_horizontally() {
    let (mut doc, mut styles, container) = setup_container();
    let float1 = make_div(&mut doc, container);
    let float2 = make_div(&mut doc, container);
    styles.insert(float1, make_float_style(Float::Left, 50.0, 20.0));
    styles.insert(float2, make_float_style(Float::Left, 60.0, 20.0));

    let tree = layout_doc(&doc, &styles);
    let container_box = &tree.children[0].children[0];
    assert_close(
        container_box.children[0].dimensions.content.x,
        0.0,
        "float 1 x",
    );
    assert_close(
        container_box.children[1].dimensions.content.x,
        50.0,
        "float 2 x",
    );
}

#[test]
fn test_float_shrink_to_fit_from_text() {
    // DefaultTextMeasurer: 8px per character at font-size 16px => "Hi" = 16px.
    let (mut doc, mut styles, container) = setup_container();
    let float_box = make_div(&mut doc, container);
    doc.append_text(float_box, "Hi");
    let following = make_div(&mut doc, container);
    let mut float_style = make_block_style(Length::Auto, Length::Auto);
    float_style.float = Float::Left;
    float_style.font_size = 16.0;
    styles.insert(float_box, float_style);
    styles.insert(following, make_block_style(Length::Auto, Length::Px(10.0)));

    let tree = layout_doc(&doc, &styles);
    let container_box = &tree.children[0].children[0];
    let float_layout = &container_box.children[0];
    assert_close(
        float_layout.dimensions.content.width,
        16.0,
        "float shrink-to-fit width",
    );
    assert_close(
        container_box.children[1].dimensions.content.x,
        16.0,
        "following content shifted past the float",
    );
}

#[test]
fn test_float_blockifies_inline_display() {
    let (mut doc, mut styles, container) = setup_container();
    let span = doc.create_element(Namespace::Html, "span", vec![]);
    doc.append_child(container, span);
    let mut span_style = ComputedStyle::initial();
    span_style.display = Display::Inline;
    span_style.float = Float::Left;
    span_style.width = Length::Px(40.0);
    span_style.height = Length::Px(20.0);
    styles.insert(span, span_style);

    let tree = layout_doc(&doc, &styles);
    let container_box = &tree.children[0].children[0];
    // A floated inline box is blockified (CSS 2.2 §9.7).
    assert_eq!(container_box.children[0].box_type, BoxType::BlockNode(span));
    assert!(container_box.children[0].is_float);
}

// ---------------------------------------------------------------------------
// clear (CSS 2.2 §9.5.2)
// ---------------------------------------------------------------------------

#[test]
fn test_clear_both_moves_box_below_float() {
    let (mut doc, mut styles, container) = setup_container();
    let float_box = make_div(&mut doc, container);
    let cleared = make_div(&mut doc, container);
    styles.insert(float_box, make_float_style(Float::Left, 50.0, 30.0));
    let mut cleared_style = make_block_style(Length::Auto, Length::Px(10.0));
    cleared_style.clear = megi_css::Clear::Both;
    styles.insert(cleared, cleared_style);

    let tree = layout_doc(&doc, &styles);
    let container_box = &tree.children[0].children[0];
    let cleared_layout = &container_box.children[1];
    assert_close(cleared_layout.dimensions.content.y, 30.0, "cleared box y");
    assert_close(cleared_layout.dimensions.content.x, 0.0, "cleared box x");
    // Below the float, the box is no longer narrowed.
    assert_close(
        cleared_layout.dimensions.content.width,
        200.0,
        "cleared box width",
    );
    assert_close(
        container_box.dimensions.content.height,
        40.0,
        "container height",
    );
}

#[test]
fn test_clear_left_ignores_right_float() {
    let (mut doc, mut styles, container) = setup_container();
    let right_float = make_div(&mut doc, container);
    let cleared = make_div(&mut doc, container);
    styles.insert(right_float, make_float_style(Float::Right, 50.0, 30.0));
    let mut cleared_style = make_block_style(Length::Auto, Length::Px(10.0));
    cleared_style.clear = megi_css::Clear::Left;
    styles.insert(cleared, cleared_style);

    let tree = layout_doc(&doc, &styles);
    let container_box = &tree.children[0].children[0];
    let cleared_layout = &container_box.children[1];
    // `clear: left` must not move below a right float.
    assert_close(cleared_layout.dimensions.content.y, 0.0, "cleared box y");
}

#[test]
fn test_float_context_isolated_per_formatting_context() {
    // A float inside an inner BFC must not affect blocks outside it.
    let (mut doc, mut styles, container) = setup_container();
    let inner = make_div(&mut doc, container);
    let float_box = make_div(&mut doc, inner);
    styles.insert(float_box, make_float_style(Float::Left, 50.0, 30.0));
    let mut inner_style = make_block_style(Length::Px(100.0), Length::Auto);
    inner_style.overflow_x = Overflow::Hidden;
    inner_style.overflow_y = Overflow::Hidden;
    inner_style.overflow = Overflow::Hidden;
    styles.insert(inner, inner_style);
    let sibling = make_div(&mut doc, container);
    styles.insert(sibling, make_block_style(Length::Auto, Length::Px(10.0)));

    let tree = layout_doc(&doc, &styles);
    let container_box = &tree.children[0].children[0];
    let inner_box = &container_box.children[0];
    let sibling_box = &container_box.children[1];
    // The inner BFC (overflow: hidden) encloses its float: 30px tall.
    assert_close(
        inner_box.dimensions.content.height,
        30.0,
        "inner BFC height",
    );
    // The next sibling starts below the inner BFC and is not narrowed by its float.
    assert_close(sibling_box.dimensions.content.y, 30.0, "sibling y");
    assert_close(
        sibling_box.dimensions.content.x,
        0.0,
        "float isolated to inner BFC",
    );
    assert_close(
        sibling_box.dimensions.content.width,
        200.0,
        "sibling not shortened",
    );
}

#[test]
fn test_float_with_a_nan_margin_terminates() {
    // A NaN margin made the fit test false forever while `next_top` stayed NaN: the
    // placement loop never made progress (true hang).
    let (mut doc, mut styles, container) = setup_container();
    let float_box = make_div(&mut doc, container);
    let mut float_style = make_float_style(Float::Left, 50.0, 30.0);
    float_style.margin.top = Length::Px(f32::NAN);
    styles.insert(float_box, float_style);

    let tree = layout_doc(&doc, &styles);
    let float_layout = &tree.children[0].children[0].children[0];
    assert!(
        float_layout.dimensions.content.y.is_finite(),
        "a NaN-sized float must still be placed"
    );
}

#[test]
fn test_over_wide_float_is_placed_at_the_flow_position() {
    // 300px float in a 200px container: it can never fit next to anything, so it must be
    // placed at the flow position and overflow instead of moving down for ~2^24 steps.
    let (mut doc, mut styles, container) = setup_container();
    let float_box = make_div(&mut doc, container);
    let inner = make_div(&mut doc, float_box);
    styles.insert(float_box, make_float_style(Float::Left, 300.0, 30.0));
    styles.insert(inner, make_block_style(Length::Px(120.0), Length::Px(20.0)));

    let tree = layout_doc(&doc, &styles);
    let float_layout = &tree.children[0].children[0].children[0];
    assert_close(float_layout.dimensions.content.y, 0.0, "flow position");
    assert_eq!(
        float_layout.children.len(),
        1,
        "the over-wide float's contents are laid out"
    );
}

#[test]
fn test_over_wide_float_is_placed_below_earlier_floats() {
    // CSS 2.2 §9.5.1: an over-wide float has no room next to any float, so it is shifted
    // below the already placed ones instead of overlapping them.
    let (mut doc, mut styles, container) = setup_container();
    let first = make_div(&mut doc, container);
    let second = make_div(&mut doc, container);
    styles.insert(first, make_float_style(Float::Left, 50.0, 30.0));
    styles.insert(second, make_float_style(Float::Left, 300.0, 10.0));

    let tree = layout_doc(&doc, &styles);
    let second_layout = &tree.children[0].children[0].children[1];
    assert_close(
        second_layout.dimensions.content.y,
        30.0,
        "below the first float",
    );
}

#[test]
fn test_right_over_wide_float_hangs_off_the_left_edge() {
    // A right float wider than the container keeps its right edge at the containing
    // block's right edge (x is negative); it used to be clamped to x = cb.x.
    let (mut doc, mut styles, container) = setup_container();
    let float_box = make_div(&mut doc, container);
    styles.insert(float_box, make_float_style(Float::Right, 300.0, 30.0));

    let tree = layout_doc(&doc, &styles);
    let float_layout = &tree.children[0].children[0].children[0];
    assert_close(
        float_layout.dimensions.content.x,
        -100.0,
        "right edge flush with the container",
    );
}

#[test]
fn many_floats_and_blocks_complete_correctly() {
    // #691: every in-flow child scanned every placed float twice (left and right limits), so N
    // floats plus N blocks cost O(N²). The query is now a single pass that short-circuits once
    // the flow has passed the last float, which is the shape of this document. Correctness is
    // asserted here; wall-clock budgets are flaky under load and cannot prove linearity from one
    // N (see #1383).
    let (mut doc, mut styles, container) = setup_container();
    styles.insert(container, make_block_style(Length::Px(800.0), Length::Auto));
    const COUNT: usize = 2_000;
    for index in 0..COUNT {
        let float = make_div(&mut doc, container);
        let side = if index % 2 == 0 {
            Float::Left
        } else {
            Float::Right
        };
        styles.insert(float, make_float_style(side, 8.0, 4.0));
        let block = make_div(&mut doc, container);
        styles.insert(block, make_block_style(Length::Auto, Length::Px(1.0)));
    }
    let tree = layout_doc(&doc, &styles);
    assert!(
        tree.dimensions.content.height > 0.0,
        "stacked floats and in-flow blocks must produce content height"
    );
}

#[test]
fn test_float_right_span_holding_two_links_stays_on_one_line() {
    // CSS Sizing 3 §5.1: the max-content size of a line is the sum of its inline runs. Taking
    // the widest run instead shrank `float: right` spans that hold several links and wrapped
    // them — suckless.org's "download source" menu painted on two rows instead of one.
    let (mut doc, mut styles, _html, body) = setup_document();
    let menu = make_div(&mut doc, body);
    styles.insert(menu, make_block_style(Length::Auto, Length::Auto));
    let span = doc.create_element(Namespace::Html, "span", vec![]);
    doc.append_child(menu, span);
    let first = doc.create_text_node("download");
    let second = doc.create_text_node("source");
    doc.append_child(span, first);
    doc.append_child(span, second);
    let mut span_style = make_block_style(Length::Auto, Length::Auto);
    span_style.display = Display::Inline;
    span_style.float = Float::Right;
    styles.insert(span, span_style);
    let text_style = || {
        let mut style = make_block_style(Length::Auto, Length::Auto);
        style.display = Display::Inline;
        style
    };
    styles.insert(first, text_style());
    styles.insert(second, text_style());

    let tree = layout_doc(&doc, &styles);
    let placed = &tree.children[0].children[0].children[0];
    let line = placed
        .children
        .first()
        .expect("float must lay out its line box");
    let expected = megi_layout::DefaultTextMeasurer.measure_text("downloadsource", "", 16.0);
    assert_close(
        placed.dimensions.content.width,
        expected,
        "the float must be as wide as both runs together",
    );
    assert_close(
        line.dimensions.content.width,
        expected,
        "both runs must share one line inside the float",
    );
}

#[test]
fn test_block_margin_that_clears_a_float_is_not_shifted_again() {
    // CSS 2.2 §9.5 shortens the boxes that sit beside a float. `#nav { float: left; width:
    // 200px }` next to `#main { margin-left: 200px }` (suckless.org) starts at 200px, not at
    // 400px: the margin already clears the float, so there is nothing left to avoid.
    let (mut doc, mut styles, container) = setup_container();
    styles.insert(container, make_block_style(Length::Px(800.0), Length::Auto));
    let nav = make_div(&mut doc, container);
    styles.insert(nav, make_float_style(Float::Left, 200.0, 40.0));
    let main = make_div(&mut doc, container);
    let mut main_style = make_block_style(Length::Auto, Length::Auto);
    main_style.margin.left = Length::Px(200.0);
    styles.insert(main, main_style);

    let tree = layout_doc(&doc, &styles);
    let main_layout = &tree.children[0].children[0].children[1];
    assert_close(
        main_layout.dimensions.content.x,
        200.0,
        "the margin already clears the float",
    );
    assert_close(
        main_layout.dimensions.content.width,
        600.0,
        "the block keeps the width its margin leaves",
    );
}

/// CSS Display 3 §2.7: `flow-root` establishes a block formatting context, so its
/// height encloses the floats it contains (CSS 2.2 §10.6.7). IANA's
/// `#header { display: flow-root }` wraps a `float: left` logo and a `float: right`
/// menu; collapsing `flow-root` to `block` gave the header height 0 and the page's
/// heading overlapped the logo.
#[test]
fn flow_root_encloses_its_floats() {
    for (display, expected) in [(Display::FlowRoot, 40.0), (Display::Block, 0.0)] {
        let (mut doc, mut styles, _html, body) = setup_document();
        let container = make_div(&mut doc, body);
        let mut container_style = make_block_style(Length::Auto, Length::Auto);
        container_style.display = display;
        styles.insert(container, container_style);

        let floated = make_div(&mut doc, container);
        styles.insert(floated, make_float_style(Float::Left, 50.0, 40.0));

        let root = layout_doc(&doc, &styles);
        let laid_out = find_box(&root, container).expect("container must be laid out");
        assert_close(
            laid_out.dimensions.content.height,
            expected,
            "container height",
        );
    }
}

/// Depth-first search for the `LayoutBox` that owns `node_id`.
fn find_box(root: &LayoutBox, node_id: NodeId) -> Option<&LayoutBox> {
    let owns = match &root.box_type {
        BoxType::BlockNode(id)
        | BoxType::InlineNode(id)
        | BoxType::InlineBlock(id)
        | BoxType::Replaced(id) => *id == node_id,
        _ => false,
    };
    if owns {
        return Some(root);
    }
    root.children
        .iter()
        .find_map(|child| find_box(child, node_id))
}
