//! TDD & equivalence tests for parallel display list construction (M8).

use std::fmt::Write as _;

use megi_core::{Attribute, Document, Namespace, NodeId};
use megi_css::{MediaContext, resolve_document_styles_with_media};
use megi_layout::{LayoutBox, Rect};
use megi_paint::{
    BackgroundImages, ImageStore, build_display_list, build_display_list_parallel,
    build_display_list_with_hit_regions, build_display_list_with_hit_regions_parallel,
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

fn build_paint_tree(section_count: usize, with_stacking: bool) -> (LayoutBox, Rect) {
    let mut css = String::from(
        "body { margin: 0; font-family: sans-serif; background: #ffffff; }\n\
         #app { width: 760px; }\n\
         section { padding: 8px; margin: 6px; border: 1px solid #cbd5e1; border-radius: 6px; background: #f8fafc; }\n\
         .zpos { position: relative; z-index: 2; }\n\
         .zneg { position: relative; z-index: -1; }\n\
         .fade { opacity: 0.85; overflow: hidden; border-radius: 4px; }\n",
    );
    for i in 0..8usize {
        let _ = writeln!(css, ".b{i} {{ border-left-width: {}px; }}", 1 + (i % 4));
    }

    let mut doc = Document::new();
    let root = doc.root();
    let html = elem(&mut doc, root, "html", Vec::new());
    let body = elem(&mut doc, html, "body", Vec::new());
    let app = elem(&mut doc, body, "div", vec![attr("id", "app")]);

    for i in 0..section_count {
        let mut attrs = vec![attr("class", format!("b{}", i % 8))];
        if with_stacking && i % 5 == 0 {
            attrs.push(attr("class", "zpos"));
        } else if with_stacking && i % 7 == 0 {
            attrs.push(attr("class", "zneg fade"));
        }
        let sec = elem(&mut doc, app, "section", attrs);
        elem_text(&mut doc, sec, "h2", Vec::new(), &format!("Title {i}"));
        let ol = elem(&mut doc, sec, "ol", Vec::new());
        elem_text(&mut doc, ol, "li", Vec::new(), "First item");
        elem_text(&mut doc, ol, "li", Vec::new(), "Second item");
        let p = elem(&mut doc, sec, "p", Vec::new());
        elem_text(
            &mut doc,
            p,
            "a",
            vec![attr("href", format!("/item/{i}"))],
            "Open",
        );
    }

    let styles = resolve_document_styles_with_media(
        &doc,
        Some(&css),
        MediaContext::with_viewport(800.0, 600.0),
    );
    let viewport = Rect::new(0.0, 0.0, 800.0, 600.0);
    let layout_root = megi_layout::layout_document(&doc, &styles, viewport).expect("layout root");
    (layout_root, viewport)
}

#[test]
fn parallel_display_list_is_exact_match_across_thread_counts() {
    let (layout_root, viewport) = build_paint_tree(64, false);
    let expected = build_display_list(&layout_root, viewport);
    for threads in [1usize, 2, 4, 8] {
        let actual = build_display_list_parallel(&layout_root, viewport, threads);
        assert_eq!(
            expected, actual,
            "display list mismatch for threads={threads}"
        );
    }
}

#[test]
fn parallel_hit_regions_and_stacking_contexts_match_sequential() {
    let (layout_root, viewport) = build_paint_tree(48, true);
    let images = ImageStore::new();
    let backgrounds = BackgroundImages::new();
    let (exp_dl, exp_hits) =
        build_display_list_with_hit_regions(&layout_root, viewport, &images, &backgrounds);
    let (act_dl, act_hits) = build_display_list_with_hit_regions_parallel(
        &layout_root,
        viewport,
        &images,
        &backgrounds,
        4,
    );
    assert_eq!(exp_dl, act_dl, "stacking display list mismatch");
    assert_eq!(exp_hits, act_hits, "hit regions mismatch");
}
