//! TDD & equivalence tests for parallel box tree construction and BFC layout (M8).

use std::collections::HashMap;
use std::fmt::Write as _;

use megi_core::{Attribute, Document, Namespace, NodeId};
use megi_css::{ComputedStyle, MediaContext, PseudoStyles};
use megi_layout::{
    FontTextMeasurer, LayoutBox, Rect, layout_document, layout_document_parallel,
    layout_document_with_measurer_and_pseudos, layout_document_with_measurer_and_pseudos_parallel,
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
    assert!(doc.append_child(parent, id));
    id
}

fn elem_text(
    doc: &mut Document,
    parent: NodeId,
    tag: &str,
    attrs: Vec<Attribute>,
    text: &str,
) -> NodeId {
    let id = elem(doc, parent, tag, attrs);
    let txt = doc.create_text_node(text);
    assert!(doc.append_child(id, txt));
    id
}

fn build_large_html_doc(
    section_count: usize,
    with_edge_cases: bool,
) -> (Document, HashMap<NodeId, ComputedStyle>, PseudoStyles) {
    let mut css = String::from(
        "body { margin: 0; font-family: sans-serif; }\n\
         #app { width: 760px; margin: 0 auto; }\n\
         section { padding: 6px; margin-bottom: 10px; border: 1px solid #ccc; }\n\
         h2::before { content: '#'; }\n\
         .sticky-hdr { position: sticky; top: 4px; }\n\
         .flex-row { display: flex; gap: 8px; }\n\
         .grid-box { display: grid; grid-template-columns: 1fr 1fr; gap: 4px; }\n\
         .clipped { overflow: hidden; height: 40px; }\n\
         .floated { float: left; width: 60px; height: 20px; }\n\
         .shifted { transform: translateX(6px); }\n\
         .abs-host { position: relative; }\n\
         .abs-child { position: absolute; top: 2px; right: 2px; }\n",
    );
    for i in 0..16usize {
        let _ = writeln!(css, ".c{i} {{ padding-left: {}px; }}", 4 + i);
    }

    let mut doc = Document::new();
    let doc_root = doc.root();
    let html = elem(&mut doc, doc_root, "html", Vec::new());
    let body = elem(&mut doc, html, "body", Vec::new());
    let app = elem(&mut doc, body, "div", vec![attr("id", "app")]);

    if with_edge_cases {
        elem_text(&mut doc, app, "div", vec![attr("class", "floated")], "F");
        elem_text(&mut doc, app, "div", Vec::new(), "After float");
        elem_text(
            &mut doc,
            app,
            "div",
            vec![attr("style", "clear:both")],
            "Cleared",
        );
    }

    for i in 0..section_count {
        let sec = elem(
            &mut doc,
            app,
            "section",
            vec![
                attr("id", format!("s-{i}")),
                attr("class", format!("c{}", i % 16)),
            ],
        );
        elem_text(
            &mut doc,
            sec,
            "h2",
            vec![attr("class", "sticky-hdr")],
            &format!("Section {i}"),
        );
        let p = elem(&mut doc, sec, "p", Vec::new());
        let t1 = doc.create_text_node("Hello ");
        assert!(doc.append_child(p, t1));
        elem_text(&mut doc, p, "b", Vec::new(), "world");
        let t2 = doc.create_text_node(" and ");
        assert!(doc.append_child(p, t2));
        elem_text(
            &mut doc,
            p,
            "a",
            vec![attr("href", format!("/p/{i}"))],
            &format!("link {i}"),
        );

        let ul = elem(&mut doc, sec, "ul", Vec::new());
        elem_text(&mut doc, ul, "li", Vec::new(), "One");
        elem_text(&mut doc, ul, "li", Vec::new(), "Two");

        let tbl = elem(&mut doc, sec, "table", Vec::new());
        let tr = elem(&mut doc, tbl, "tr", Vec::new());
        elem_text(&mut doc, tr, "td", Vec::new(), "r0c0");
        elem_text(&mut doc, tr, "td", Vec::new(), "r0c1");

        if with_edge_cases && i % 5 == 0 {
            let flex = elem(&mut doc, sec, "div", vec![attr("class", "flex-row")]);
            elem_text(&mut doc, flex, "span", Vec::new(), "A");
            elem_text(&mut doc, flex, "span", Vec::new(), "B");

            let grid = elem(&mut doc, sec, "div", vec![attr("class", "grid-box")]);
            elem_text(&mut doc, grid, "div", Vec::new(), "G1");
            elem_text(&mut doc, grid, "div", Vec::new(), "G2");

            let clipped = elem(&mut doc, sec, "div", vec![attr("class", "clipped")]);
            elem_text(&mut doc, clipped, "p", Vec::new(), "Overflow line");

            let abs_host = elem(&mut doc, sec, "div", vec![attr("class", "abs-host")]);
            elem_text(
                &mut doc,
                abs_host,
                "span",
                vec![attr("class", "abs-child")],
                "X",
            );

            elem_text(
                &mut doc,
                sec,
                "div",
                vec![attr("class", "shifted")],
                "Moved",
            );
        }
    }

    let (styles, pseudos) = megi_css::resolve_document_styles_with_pseudos(
        &doc,
        Some(&css),
        MediaContext::with_viewport(800.0, 600.0),
    );
    (doc, styles, pseudos)
}

fn assert_layout_trees_match(expected: &LayoutBox, actual: &LayoutBox, path: &str) {
    assert_eq!(
        expected.children.len(),
        actual.children.len(),
        "child count mismatch at {path}"
    );
    let eb = expected.dimensions.border_box();
    let ab = actual.dimensions.border_box();
    let tol = 1e-4_f32.max(eb.y.abs() * 2e-6).max(eb.height.abs() * 2e-6);
    assert!(
        (eb.x - ab.x).abs() <= 1e-4
            && (eb.y - ab.y).abs() <= tol
            && (eb.width - ab.width).abs() <= 1e-4
            && (eb.height - ab.height).abs() <= tol,
        "geometry mismatch at {path}: expected {eb:?}, got {ab:?} (tol={tol})"
    );
    assert_eq!(
        expected.establishes_stacking_context, actual.establishes_stacking_context,
        "stacking context mismatch at {path}"
    );
    assert_eq!(expected.clip, actual.clip, "clip mismatch at {path}");
    for (idx, (ec, ac)) in expected
        .children
        .iter()
        .zip(actual.children.iter())
        .enumerate()
    {
        assert_layout_trees_match(ec, ac, &format!("{path}/{idx}"));
    }
}

#[test]
fn parallel_layout_matches_sequential_default_measurer() {
    let (doc, styles, _) = build_large_html_doc(64, false);
    let viewport = Rect::new(0.0, 0.0, 800.0, 600.0);
    let expected = layout_document(&doc, &styles, viewport).expect("seq layout");
    let baseline_par = layout_document_parallel(&doc, &styles, viewport, 2).expect("par-2 layout");
    assert_layout_trees_match(&expected, &baseline_par, "root");
    for threads in [1usize, 4, 8] {
        let actual =
            layout_document_parallel(&doc, &styles, viewport, threads).expect("par layout");
        assert_layout_trees_match(&expected, &actual, "root");
        if threads > 1 {
            assert_eq!(
                baseline_par, actual,
                "parallel layout must be bit-for-bit identical across worker counts"
            );
        }
    }
}

/// Builds `html > body` with `flat_siblings` plain rows followed by a
/// `display: contents` wrapper holding another `display: contents` wrapper and a
/// single `<p>` leaf. Returns the wrapper ids and the leaf so the test can assert
/// which nodes generate boxes.
fn build_nested_contents_doc(
    flat_siblings: usize,
) -> (
    Document,
    HashMap<NodeId, ComputedStyle>,
    NodeId,
    NodeId,
    NodeId,
) {
    let mut doc = Document::new();
    let doc_root = doc.root();
    let html = elem(&mut doc, doc_root, "html", Vec::new());
    let body = elem(&mut doc, html, "body", Vec::new());
    for i in 0..flat_siblings {
        elem_text(
            &mut doc,
            body,
            "div",
            vec![attr("class", "row")],
            &format!("r{i}"),
        );
    }
    let outer = elem(&mut doc, body, "div", vec![attr("class", "contents")]);
    let inner = elem(&mut doc, outer, "div", vec![attr("class", "contents")]);
    let leaf = elem_text(&mut doc, inner, "p", Vec::new(), "leaf");
    let css = "body { margin: 0; }\n\
               .row { height: 10px; }\n\
               .contents { display: contents; }\n";
    let (styles, _pseudos) = megi_css::resolve_document_styles_with_pseudos(
        &doc,
        Some(css),
        MediaContext::with_viewport(800.0, 600.0),
    );
    (doc, styles, outer, inner, leaf)
}

fn has_box_for(root: &LayoutBox, id: NodeId) -> bool {
    root.node_id() == Some(id) || root.children.iter().any(|child| has_box_for(child, id))
}

fn collect_box_types(root: &LayoutBox, out: &mut Vec<String>) {
    out.push(format!("{:?}", root.box_type));
    for child in &root.children {
        collect_box_types(child, out);
    }
}

fn assert_contents_hoisted(flat_siblings: usize) {
    let (doc, styles, outer, inner, leaf) = build_nested_contents_doc(flat_siblings);
    let viewport = Rect::new(0.0, 0.0, 800.0, 600.0);
    let expected = layout_document(&doc, &styles, viewport).expect("seq layout");
    let actual = layout_document_parallel(&doc, &styles, viewport, 4).expect("par layout");

    // CSS Display 3 §2.5: `display: contents` generates no box, at any nesting
    // level; the leaf <p> is hoisted into <body> and must generate a box.
    assert!(
        !has_box_for(&expected, outer),
        "sequential: outer contents box"
    );
    assert!(
        !has_box_for(&expected, inner),
        "sequential: inner contents box"
    );
    assert!(has_box_for(&expected, leaf), "sequential: leaf <p> box");
    assert!(!has_box_for(&actual, outer), "parallel: outer contents box");
    assert!(!has_box_for(&actual, inner), "parallel: inner contents box");
    assert!(has_box_for(&actual, leaf), "parallel: leaf <p> box");

    let mut expected_types = Vec::new();
    collect_box_types(&expected, &mut expected_types);
    let mut actual_types = Vec::new();
    collect_box_types(&actual, &mut actual_types);
    assert_eq!(
        expected_types, actual_types,
        "parallel box tree must match the sequential box tree"
    );
}

#[test]
fn parallel_builder_hoists_nested_display_contents_across_workers() {
    // 15 plain rows + one nested `contents` chain: one-level flattening yields
    // 16 body children, so the parallel worker pool builds the body's children
    // and the second `contents` level is no longer hoisted.
    assert_contents_hoisted(15);
}

#[test]
fn parallel_builder_hoists_nested_display_contents_in_shallow_wrappers() {
    // The shallow <html>/<body> descent also flattens `contents` wrappers while
    // looking for a wide container, so nested wrappers must be hoisted here too.
    assert_contents_hoisted(0);
}

#[test]
fn parallel_layout_matches_sequential_with_font_measurer_and_edge_cases() {
    let (doc, styles, pseudos) = build_large_html_doc(48, true);
    let viewport = Rect::new(0.0, 0.0, 800.0, 600.0);
    let measurer = FontTextMeasurer::bundled().expect("bundled fonts");
    let expected = layout_document_with_measurer_and_pseudos(
        &doc, &styles, &pseudos, viewport, &measurer, None,
    )
    .expect("seq font layout");
    let actual = layout_document_with_measurer_and_pseudos_parallel(
        &doc, &styles, &pseudos, viewport, &measurer, None, 4,
    )
    .expect("par font layout");
    assert_layout_trees_match(&expected, &actual, "root");
}

/// Builds `html > body` followed by `depth` nested `display: contents` wrappers
/// and a `<p>leaf</p>` at the bottom. Returns the leaf `<p>`.
fn build_long_contents_chain(depth: usize) -> (Document, HashMap<NodeId, ComputedStyle>, NodeId) {
    let mut doc = Document::new();
    let doc_root = doc.root();
    let html = elem(&mut doc, doc_root, "html", Vec::new());
    let body = elem(&mut doc, html, "body", Vec::new());
    let mut parent = body;
    for _ in 0..depth {
        parent = elem(&mut doc, parent, "div", vec![attr("class", "contents")]);
    }
    let leaf = elem_text(&mut doc, parent, "p", Vec::new(), "leaf");
    let css = "body { margin: 0; }\n\
               p { margin: 0; }\n\
               .contents { display: contents; }\n";
    let (styles, _pseudos) = megi_css::resolve_document_styles_with_pseudos(
        &doc,
        Some(css),
        MediaContext::with_viewport(800.0, 600.0),
    );
    (doc, styles, leaf)
}

fn find_box(root: &LayoutBox, id: NodeId) -> Option<&LayoutBox> {
    if root.node_id() == Some(id) {
        return Some(root);
    }
    root.children.iter().find_map(|child| find_box(child, id))
}

fn collect_text(root: &LayoutBox, out: &mut Vec<String>) {
    if let megi_layout::BoxType::TextNode(text) = &root.box_type {
        out.push(text.clone());
    }
    for child in &root.children {
        collect_text(child, out);
    }
}

#[test]
fn display_contents_chain_longer_than_the_tree_depth_budget_keeps_its_content() {
    // `MAX_TREE_BUILD_DEPTH` (crates/layout/src/tree_builder.rs) is 256 and the
    // chain below is 300 wrappers deep: once the hoisting budget ran out the
    // subtree was dropped, so the <p> generated no box and its text never
    // painted. CSS Display 3 §2.5: a `display: contents` element generates no
    // box of its own and is replaced by its contents, so the wrappers cannot
    // consume the box-depth budget.
    let (doc, styles, leaf) = build_long_contents_chain(300);
    let viewport = Rect::new(0.0, 0.0, 800.0, 600.0);

    let seq = layout_document(&doc, &styles, viewport).expect("seq layout");
    let seq_leaf = find_box(&seq, leaf).expect("sequential: leaf <p> must generate a box");
    assert!(
        seq_leaf.dimensions.content.height > 0.0,
        "sequential: leaf <p> must have a used height, got {:?}",
        seq_leaf.dimensions.content
    );
    let mut seq_text = Vec::new();
    collect_text(&seq, &mut seq_text);
    assert_eq!(
        seq_text,
        vec!["leaf".to_string()],
        "sequential: the leaf text must be laid out"
    );

    let par = layout_document_parallel(&doc, &styles, viewport, 4).expect("par layout");
    let par_leaf = find_box(&par, leaf).expect("parallel: leaf <p> must generate a box");
    assert!(
        par_leaf.dimensions.content.height > 0.0,
        "parallel: leaf <p> must have a used height, got {:?}",
        par_leaf.dimensions.content
    );
    let mut par_text = Vec::new();
    collect_text(&par, &mut par_text);
    assert_eq!(
        par_text,
        vec!["leaf".to_string()],
        "parallel: the leaf text must be laid out"
    );
    assert_layout_trees_match(&seq, &par, "root");
}

#[test]
fn parallel_builder_hoists_a_long_contents_chain_beside_wide_siblings() {
    // Same defect through the worker pool: 20 rows make <body> wide enough for
    // `build_children_parallel`, and the 300-deep `contents` chain is flattened
    // by the same budgeted visitor the sequential builder mirrors.
    let (mut doc, _leaf_styles, leaf) = build_long_contents_chain(300);
    let body = doc.body().expect("body");
    for i in 0..20 {
        elem_text(
            &mut doc,
            body,
            "div",
            vec![attr("class", "row")],
            &format!("r{i}"),
        );
    }
    let css = "body { margin: 0; }\n\
               .row { height: 10px; }\n\
               .contents { display: contents; }\n";
    let (styles, _pseudos) = megi_css::resolve_document_styles_with_pseudos(
        &doc,
        Some(css),
        MediaContext::with_viewport(800.0, 600.0),
    );
    let viewport = Rect::new(0.0, 0.0, 800.0, 600.0);

    let par = layout_document_parallel(&doc, &styles, viewport, 4).expect("par layout");
    assert!(has_box_for(&par, leaf), "parallel: leaf <p> box");
    let seq = layout_document(&doc, &styles, viewport).expect("seq layout");
    assert!(has_box_for(&seq, leaf), "sequential: leaf <p> box");
    assert_layout_trees_match(&seq, &par, "root");
}
