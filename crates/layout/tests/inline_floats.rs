//! Floats inside an inline formatting context (CSS 2.2 §9.4.2, §9.5).
//!
//! A float nested in a block container whose children are all inline-level belongs to
//! that container's formatting context: it is placed out of flow and the line boxes of
//! the paragraph are shortened beside it (CSS 2.2 §9.5: "the line boxes ... are
//! shortened"). Lines below the float recover the full content width.
//!
//! The geometry is asserted with concrete positions on purpose: opaque snapshots would
//! not pin the two halves of the contract (the float is a child of the formatting
//! context, and the line boxes avoid it).

use std::collections::HashMap;

use megi_core::{Attribute, Document, Namespace, NodeId};
use megi_css::{ComputedStyle, MediaContext};
use megi_layout::{BoxType, LayoutBox, Rect, layout_document, layout_document_parallel};

const VIEWPORT: Rect = Rect {
    x: 0.0,
    y: 0.0,
    width: 800.0,
    height: 600.0,
};

fn attr(name: &str, value: impl Into<String>) -> Attribute {
    Attribute {
        namespace: Namespace::None,
        prefix: None,
        local_name: name.into(),
        value: value.into().encode_utf16().collect(),
    }
}

fn elem(doc: &mut Document, parent: NodeId, tag: &str, attrs: Vec<Attribute>) -> NodeId {
    let id = doc.create_element(Namespace::Html, tag, attrs);
    assert!(doc.append_child(parent, id), "append {tag}");
    id
}

/// Builds `<html><body><p>` with the CSS applied through the real style resolver so the
/// tests exercise the same box tree the renderer sees.
fn paragraph_document(
    css: &str,
    build: impl FnOnce(&mut Document, NodeId),
) -> (Document, HashMap<NodeId, ComputedStyle>) {
    let mut doc = Document::new();
    let root = doc.root();
    let html = elem(&mut doc, root, "html", Vec::new());
    let body = elem(&mut doc, html, "body", Vec::new());
    let p = elem(&mut doc, body, "p", vec![attr("class", "para")]);
    build(&mut doc, p);
    let (styles, _pseudos) = megi_css::resolve_document_styles_with_pseudos(
        &doc,
        Some(css),
        MediaContext::with_viewport(VIEWPORT.width, VIEWPORT.height),
    );
    (doc, styles)
}

fn layout(doc: &Document, styles: &HashMap<NodeId, ComputedStyle>) -> LayoutBox {
    layout_document(doc, styles, VIEWPORT).expect("layout must succeed")
}

/// The paragraph box: root → body → p.
fn paragraph(tree: &LayoutBox) -> &LayoutBox {
    &tree.children[0].children[0]
}

fn line_boxes(container: &LayoutBox) -> Vec<&LayoutBox> {
    container
        .children
        .iter()
        .filter(|child| child.is_line_box())
        .collect()
}

fn float_boxes(container: &LayoutBox) -> Vec<&LayoutBox> {
    container
        .children
        .iter()
        .filter(|child| child.is_float)
        .collect()
}

fn assert_close(actual: f32, expected: f32, what: &str) {
    assert!(
        (actual - expected).abs() <= 0.01,
        "{what}: expected {expected}, got {actual}"
    );
}

fn long_text() -> String {
    // Five-letter words: with `DefaultTextMeasurer` at font-size 16px each word is 40px
    // and each space 8px, so the exact wrap points below are easy to reason about.
    "alpha bravo charlie delta echo foxtrot golf hotel india juliet kilo lima".to_string()
}

const BASE_CSS: &str = "body { margin: 0; } .para { width: 200px; }";

#[test]
fn left_float_is_placed_in_the_inline_formatting_context_and_shortens_lines() {
    let css = format!("{BASE_CSS} img {{ float: left; width: 50px; height: 50px; }}");
    let (doc, styles) = paragraph_document(&css, |doc, p| {
        let _img = elem(doc, p, "img", Vec::new());
        doc.append_text(p, &long_text());
    });
    let tree = layout(&doc, &styles);
    let p = paragraph(&tree);

    // The float is a child of the paragraph's formatting context, not an atomic inline
    // box inside a line.
    let floats = float_boxes(p);
    assert_eq!(floats.len(), 1, "the floated image must be a float child");
    let image = floats[0];
    assert!(
        matches!(image.box_type, BoxType::Replaced(_)),
        "the float child is the replaced image"
    );
    assert_close(
        image.dimensions.content.x,
        p.dimensions.content.x,
        "float x",
    );
    assert_close(
        image.dimensions.content.y,
        p.dimensions.content.y,
        "float y",
    );
    assert_close(image.dimensions.content.width, 50.0, "float width");
    assert_close(image.dimensions.content.height, 50.0, "float height");

    // Lines that intersect the float (lines 1-3; line height is 19.2 = 1.2 * 16px) are
    // shortened from the left by its 50px margin box.
    let lines = line_boxes(p);
    assert!(lines.len() >= 4, "the text must wrap to at least 4 lines");
    for (index, line) in lines.iter().take(3).enumerate() {
        assert_close(
            line.dimensions.content.x,
            p.dimensions.content.x + 50.0,
            &format!("line {index} x (shortened by the left float)"),
        );
        assert_close(
            line.dimensions.content.width,
            150.0,
            &format!("line {index} width (200 - 50)"),
        );
    }
    // The text itself starts at the float's right edge.
    let first_text = &lines[0].children[0];
    assert_close(
        first_text.dimensions.content.x,
        p.dimensions.content.x + 50.0,
        "first text fragment x",
    );
    // Below the float (line 4 starts at y = 57.6 > 50) the full width is available again.
    let below = lines[3];
    assert_close(
        below.dimensions.content.x,
        p.dimensions.content.x,
        "line 4 x (float ended)",
    );
    assert_close(below.dimensions.content.width, 200.0, "line 4 width");
}

#[test]
fn right_float_shortens_lines_from_the_right() {
    let css = format!("{BASE_CSS} img {{ float: right; width: 50px; height: 50px; }}");
    let (doc, styles) = paragraph_document(&css, |doc, p| {
        let _img = elem(doc, p, "img", Vec::new());
        doc.append_text(p, &long_text());
    });
    let tree = layout(&doc, &styles);
    let p = paragraph(&tree);

    let floats = float_boxes(p);
    assert_eq!(floats.len(), 1, "the floated image must be a float child");
    assert_close(
        floats[0].dimensions.content.x,
        p.dimensions.content.x + 150.0,
        "right float x (200 - 50)",
    );

    let lines = line_boxes(p);
    for (index, line) in lines.iter().take(3).enumerate() {
        assert_close(
            line.dimensions.content.x,
            p.dimensions.content.x,
            &format!("line {index} x"),
        );
        assert_close(
            line.dimensions.content.width,
            150.0,
            &format!("line {index} width (shortened on the right)"),
        );
    }
    assert_close(
        lines[3].dimensions.content.width,
        200.0,
        "line 4 recovers the full width",
    );
}

#[test]
fn short_float_only_shortens_the_lines_it_intersects() {
    // 10px tall float: only the first line (y = 0) intersects it; the second line starts
    // at y = 19.2, below the float.
    let css = format!("{BASE_CSS} img {{ float: left; width: 50px; height: 10px; }}");
    let (doc, styles) = paragraph_document(&css, |doc, p| {
        let _img = elem(doc, p, "img", Vec::new());
        doc.append_text(p, &long_text());
    });
    let tree = layout(&doc, &styles);
    let p = paragraph(&tree);

    let lines = line_boxes(p);
    assert!(lines.len() >= 2, "the text must wrap to at least 2 lines");
    assert_close(
        lines[0].dimensions.content.x,
        p.dimensions.content.x + 50.0,
        "line 1 starts past the float",
    );
    assert_close(lines[0].dimensions.content.width, 150.0, "line 1 width");
    assert_close(
        lines[1].dimensions.content.x,
        p.dimensions.content.x,
        "line 2 starts at the content edge",
    );
    assert_close(lines[1].dimensions.content.width, 200.0, "line 2 width");
}

#[test]
fn block_float_that_ends_before_the_paragraph_leaves_every_line_full_width() {
    // The float belongs to the outer block, the paragraph starts below its bottom edge,
    // so no line box may be shortened (CSS 2.2 §9.5).
    let mut doc = Document::new();
    let root = doc.root();
    let html = elem(&mut doc, root, "html", Vec::new());
    let body = elem(&mut doc, html, "body", Vec::new());
    let outer = elem(&mut doc, body, "div", Vec::new());
    let _float = elem(&mut doc, outer, "div", vec![attr("class", "floater")]);
    let _spacer = elem(&mut doc, outer, "div", vec![attr("class", "spacer")]);
    let para = elem(&mut doc, outer, "p", vec![attr("class", "para")]);
    doc.append_text(para, &long_text());
    let css = "body { margin: 0; } .para { width: 200px; margin: 0; } \
               .floater { float: left; width: 50px; height: 10px; } \
               .spacer { height: 10px; }";
    let (styles, _) = megi_css::resolve_document_styles_with_pseudos(
        &doc,
        Some(css),
        MediaContext::with_viewport(VIEWPORT.width, VIEWPORT.height),
    );
    let tree = layout(&doc, &styles);
    let outer = &tree.children[0].children[0];
    let p = &outer.children[2];
    // The 10px spacer advanced the flow to the float's bottom edge, so the paragraph
    // starts below it and no line box intersects the float.
    assert_close(
        p.dimensions.content.y,
        outer.dimensions.content.y + 10.0,
        "paragraph top",
    );
    for (index, line) in line_boxes(p).iter().enumerate() {
        assert_close(
            line.dimensions.content.x,
            p.dimensions.content.x,
            &format!("line {index} x"),
        );
        assert_close(
            line.dimensions.content.width,
            200.0,
            &format!("line {index} width"),
        );
    }
}

#[test]
fn float_starting_mid_line_shortens_that_line() {
    // Deterministic approximation documented in `inline/float_flow.rs`: a float is
    // placed at the top of the line it belongs to and the whole line is shortened, even
    // though the tokens before it were already measured at the wider width.
    let css = format!("{BASE_CSS} img {{ float: left; width: 50px; height: 50px; }}");
    let (doc, styles) = paragraph_document(&css, |doc, p| {
        doc.append_text(p, "alpha bravo ");
        let _img = elem(doc, p, "img", Vec::new());
        doc.append_text(p, &long_text());
    });
    let tree = layout(&doc, &styles);
    let p = paragraph(&tree);

    let floats = float_boxes(p);
    assert_eq!(floats.len(), 1, "the mid-line float must be a float child");
    assert_close(
        floats[0].dimensions.content.y,
        p.dimensions.content.y,
        "float y",
    );
    let lines = line_boxes(p);
    assert_close(
        lines[0].dimensions.content.x,
        p.dimensions.content.x + 50.0,
        "the line containing the float is shortened",
    );
    assert_close(lines[0].dimensions.content.width, 150.0, "line 1 width");
}

// ---------------------------------------------------------------------------
// Sequential / parallel equivalence (the parallel layout must place floats and break the
// line boxes identically).
// ---------------------------------------------------------------------------

fn assert_trees_match(expected: &LayoutBox, actual: &LayoutBox, path: &str) {
    assert_eq!(
        expected.children.len(),
        actual.children.len(),
        "child count mismatch at {path}"
    );
    assert_eq!(
        expected.box_type, actual.box_type,
        "box type mismatch at {path}"
    );
    assert_eq!(
        expected.is_float, actual.is_float,
        "float flag mismatch at {path}"
    );
    let eb = expected.dimensions.border_box();
    let ab = actual.dimensions.border_box();
    // Same tolerance as `parallel_layout_tests`: the parallel pass may sum the block
    // flow in a different order, so vertical offsets are compared relatively.
    let tol_y = 1e-4_f32.max(eb.y.abs() * 2e-6).max(eb.height.abs() * 2e-6);
    assert!(
        (eb.x - ab.x).abs() <= 1e-4
            && (eb.y - ab.y).abs() <= tol_y
            && (eb.width - ab.width).abs() <= 1e-4
            && (eb.height - ab.height).abs() <= tol_y,
        "geometry mismatch at {path}: expected {eb:?}, got {ab:?} (tol_y={tol_y})"
    );
    for (index, (ec, ac)) in expected.children.iter().zip(&actual.children).enumerate() {
        assert_trees_match(ec, ac, &format!("{path}/{index}"));
    }
}

fn many_paragraphs_document() -> (Document, HashMap<NodeId, ComputedStyle>) {
    let mut doc = Document::new();
    let root = doc.root();
    let html = elem(&mut doc, root, "html", Vec::new());
    let body = elem(&mut doc, html, "body", Vec::new());
    for index in 0..24 {
        let p = elem(
            &mut doc,
            body,
            "p",
            vec![attr("class", if index % 2 == 0 { "left" } else { "right" })],
        );
        let _img = elem(&mut doc, p, "img", Vec::new());
        doc.append_text(p, &long_text());
        doc.append_text(p, " and some follow-up words to wrap below the image");
    }
    let css = "body { margin: 0; } p { width: 260px; margin: 0 0 6px 0; } \
               img { float: left; width: 40px; height: 30px; } \
               p.right img { float: right; }";
    let (styles, _) = megi_css::resolve_document_styles_with_pseudos(
        &doc,
        Some(css),
        MediaContext::with_viewport(VIEWPORT.width, VIEWPORT.height),
    );
    (doc, styles)
}

#[test]
fn sequential_and_parallel_layout_agree_on_inline_floats() {
    let (doc, styles) = many_paragraphs_document();
    let sequential = layout_document(&doc, &styles, VIEWPORT).expect("sequential layout");
    for threads in [1usize, 2, 4] {
        let parallel =
            layout_document_parallel(&doc, &styles, VIEWPORT, threads).expect("parallel layout");
        assert_trees_match(&sequential, &parallel, &format!("threads={threads}"));
    }
}
