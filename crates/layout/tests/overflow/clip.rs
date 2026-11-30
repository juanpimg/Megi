//! BFC float containment and overflow clip rect tests (CSS 2.2 §10.6.7, §11).
//!
//! Split out of `floats.rs` to keep both files under the architecture size cap.

use std::collections::HashMap;

use megi_core::{Document, Namespace, NodeId};
use megi_css::{ComputedStyle, Display, Float, Length, Overflow};
use megi_layout::{LayoutBox, Rect, layout_document};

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

fn setup_container() -> (Document, HashMap<NodeId, ComputedStyle>, NodeId) {
    let (mut doc, mut styles, _html, body) = setup_document();
    let container = make_div(&mut doc, body);
    styles.insert(container, make_block_style(Length::Px(200.0), Length::Auto));
    (doc, styles, container)
}

// ---------------------------------------------------------------------------
// BFC float containment + overflow clip rect (CSS 2.2 §10.6.7, §11)
// ---------------------------------------------------------------------------

#[test]
fn test_overflow_hidden_bfc_height_includes_floats_and_clip() {
    let (mut doc, mut styles, container) = setup_container();
    let float_box = make_div(&mut doc, container);
    let following = make_div(&mut doc, container);
    styles.insert(float_box, make_float_style(Float::Left, 50.0, 30.0));
    styles.insert(following, make_block_style(Length::Auto, Length::Px(10.0)));
    let mut container_style = make_block_style(Length::Px(200.0), Length::Auto);
    container_style.overflow_x = Overflow::Hidden;
    container_style.overflow_y = Overflow::Hidden;
    container_style.overflow = Overflow::Hidden;
    // Recompute so the container's own box keeps its width but gains overflow.
    styles.insert(container, container_style);

    let tree = layout_doc(&doc, &styles);
    let container_box = &tree.children[0].children[0];
    // CSS 2.2 §10.6.7: a BFC root encloses its floats in auto height.
    assert_close(
        container_box.dimensions.content.height,
        30.0,
        "BFC height with float",
    );
    // Clip rectangle: the container's own padding box in absolute coordinates.
    let clip = container_box
        .clip
        .expect("overflow hidden must set a clip rect");
    assert_close(clip.x, 0.0, "clip x");
    assert_close(clip.y, 0.0, "clip y");
    assert_close(clip.width, 200.0, "clip width");
    assert_close(clip.height, 30.0, "clip height");
    // Descendants inherit the (intersected) clip.
    let following_clip = container_box.children[1].clip.expect("descendant clip");
    assert_close(following_clip.width, 200.0, "descendant clip width");
}

#[test]
fn test_overflow_visible_sets_no_clip() {
    let (mut doc, mut styles, container) = setup_container();
    let child = make_div(&mut doc, container);
    styles.insert(child, make_block_style(Length::Auto, Length::Px(10.0)));

    let tree = layout_doc(&doc, &styles);
    let container_box = &tree.children[0].children[0];
    assert!(
        container_box.clip.is_none(),
        "visible overflow must not clip"
    );
    assert!(
        container_box.children[0].clip.is_none(),
        "descendant not clipped"
    );
}

#[test]
fn test_nested_overflow_clips_intersect() {
    let (mut doc, mut styles, container) = setup_container();
    let inner = make_div(&mut doc, container);
    let mut inner_style = make_block_style(Length::Px(100.0), Length::Px(20.0));
    inner_style.overflow_x = Overflow::Clip;
    inner_style.overflow_y = Overflow::Clip;
    inner_style.overflow = Overflow::Clip;
    styles.insert(inner, inner_style);
    let mut outer_style = make_block_style(Length::Px(200.0), Length::Auto);
    outer_style.overflow_x = Overflow::Hidden;
    outer_style.overflow_y = Overflow::Hidden;
    outer_style.overflow = Overflow::Hidden;
    styles.insert(container, outer_style);

    let tree = layout_doc(&doc, &styles);
    let container_box = &tree.children[0].children[0];
    let inner_box = &container_box.children[0];
    let outer_clip = container_box.clip.expect("outer clip");
    let inner_clip = inner_box.clip.expect("inner clip");
    // The inner clip is the intersection of the outer clip and the inner padding box.
    assert_close(
        inner_clip.x,
        outer_clip.x.max(inner_box.dimensions.padding_box().x),
        "intersection x",
    );
    assert_close(inner_clip.width, 100.0, "intersection width");
    assert_close(inner_clip.height, 20.0, "intersection height");
}

#[test]
fn test_overflow_hidden_prevents_margin_collapse_with_children() {
    let (mut doc, mut styles, container) = setup_container();
    let child = make_div(&mut doc, container);
    let mut child_style = make_block_style(Length::Auto, Length::Px(10.0));
    child_style.margin.top = Length::Px(15.0);
    styles.insert(child, child_style);
    let mut container_style = make_block_style(Length::Px(200.0), Length::Auto);
    container_style.overflow_x = Overflow::Hidden;
    container_style.overflow_y = Overflow::Hidden;
    container_style.overflow = Overflow::Hidden;
    styles.insert(container, container_style);

    let tree = layout_doc(&doc, &styles);
    let container_box = &tree.children[0].children[0];
    let child_box = &container_box.children[0];
    // A BFC root does not collapse its top margin with its first child's: the 15px
    // margin applies inside the container.
    assert_close(child_box.dimensions.content.y, 15.0, "child y inside BFC");
    assert_close(
        container_box.dimensions.content.height,
        25.0,
        "BFC height (15 + 10)",
    );
}
