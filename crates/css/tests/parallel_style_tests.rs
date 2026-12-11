//! TDD & equivalence tests for parallel CSS cascade resolution (M8).

use std::collections::HashMap;
use std::fmt::Write as _;

use megi_core::{Attribute, Document, Namespace, NodeId};
use megi_css::{
    Color, ComputedStyle, MediaContext, Origin, PseudoStyles, StateContext, StyleCollection,
    resolve_document_styles_from_collection, resolve_document_styles_from_collection_parallel,
    resolve_document_styles_with_media, resolve_document_styles_with_media_parallel,
    with_calc_viewport, with_state,
};

fn attr(name: &str, value: impl Into<String>) -> Attribute {
    Attribute {
        namespace: Namespace::None,
        prefix: None,
        local_name: name.into(),
        value: value.into().encode_utf16().collect(),
    }
}

fn build_rich_document(section_count: usize) -> (Document, StyleCollection) {
    let mut css = String::from(
        ":root { --accent: #1d4ed8; font-size: 16px; }\n\
         body { margin: 0; font-family: sans-serif; }\n\
         #app { width: calc(50vw + 20px); container-type: inline-size; container-name: shell; }\n\
         section { padding: 8px; border: 1px solid #d1d5db; }\n\
         section:nth-child(odd) { background-color: #f8fafc; }\n\
         section.card h2::before { content: \">\"; color: var(--accent); }\n\
         a:hover { color: #dc2626; }\n\
         @container shell (min-width: 200px) { .badge { font-size: 14px; } }\n",
    );
    for i in 0..32usize {
        let _ = writeln!(
            css,
            ".theme-{i} {{ color: #{:02x}{:02x}{:02x}; margin-left: {}px; }}",
            (i * 17) % 251,
            (i * 31) % 251,
            (i * 53) % 251,
            (i % 9) + 2
        );
    }

    let mut doc = Document::new();
    let html = doc.create_element(Namespace::Html, "html", Vec::new());
    assert!(doc.append_child(doc.root(), html));
    let body = doc.create_element(Namespace::Html, "body", vec![attr("bgcolor", "#fafafa")]);
    assert!(doc.append_child(html, body));
    let app = doc.create_element(Namespace::Html, "div", vec![attr("id", "app")]);
    assert!(doc.append_child(body, app));

    for i in 0..section_count {
        let mut attrs = vec![attr("class", format!("card theme-{}", i % 32))];
        if i % 7 == 0 {
            attrs.push(attr("style", "padding-top: 12px;"));
        }
        let section = doc.create_element(Namespace::Html, "section", attrs);
        assert!(doc.append_child(app, section));

        let h2 = doc.create_element(Namespace::Html, "h2", Vec::new());
        let h2_text = doc.create_text_node(&format!("Heading {i}"));
        assert!(doc.append_child(h2, h2_text));
        assert!(doc.append_child(section, h2));

        let p = doc.create_element(Namespace::Html, "p", Vec::new());
        let p_text = doc.create_text_node("Body copy ");
        let link = doc.create_element(Namespace::Html, "a", vec![attr("id", format!("link-{i}"))]);
        let link_text = doc.create_text_node("click");
        assert!(doc.append_child(link, link_text));
        let badge = doc.create_element(Namespace::Html, "span", vec![attr("class", "badge")]);
        assert!(doc.append_child(p, p_text));
        assert!(doc.append_child(p, link));
        assert!(doc.append_child(p, badge));
        assert!(doc.append_child(section, p));
    }

    let mut collection = megi_css::create_user_agent_style_collection();
    collection.media = MediaContext::with_viewport(1024.0, 768.0);
    collection.add_css(&css, Origin::Author);
    (doc, collection)
}

fn find_by_id(doc: &Document, id_attr: &str) -> Option<NodeId> {
    doc.descendants(doc.root()).into_iter().find(|&node| {
        doc.node(node)
            .as_element()
            .is_some_and(|el| el.get_attribute("id").as_deref() == Some(id_attr))
    })
}

fn assert_styles_eq(
    expected: &(HashMap<NodeId, ComputedStyle>, PseudoStyles),
    actual: &(HashMap<NodeId, ComputedStyle>, PseudoStyles),
) {
    assert_eq!(expected.0.len(), actual.0.len(), "element count mismatch");
    for (node, exp) in &expected.0 {
        let act = actual.0.get(node).expect("missing node style");
        assert_eq!(exp, act, "style mismatch for node {node:?}");
    }
    assert_eq!(expected.1.len(), actual.1.len(), "pseudo count mismatch");
    for (key, exp) in &expected.1 {
        let act = actual.1.get(key).expect("missing pseudo style");
        assert_eq!(exp, act, "pseudo style mismatch for {key:?}");
    }
}

#[test]
fn parallel_style_resolution_matches_sequential_across_thread_counts() {
    let (doc, collection) = build_rich_document(320);
    let hover_target = find_by_id(&doc, "link-155").expect("hover link");
    let state = StateContext {
        hovered: Some(hover_target),
        ..StateContext::new()
    };

    let expected = with_calc_viewport(1000.0, 700.0, || {
        with_state(state, || {
            resolve_document_styles_from_collection(&doc, &collection)
        })
    });

    for threads in [1usize, 2, 4, 8] {
        let actual = with_calc_viewport(1000.0, 700.0, || {
            with_state(state, || {
                resolve_document_styles_from_collection_parallel(&doc, &collection, threads)
            })
        });
        assert_styles_eq(&expected, &actual);
    }

    let app_id = find_by_id(&doc, "app").expect("app");
    assert_eq!(
        expected.0.get(&app_id).unwrap().width,
        megi_css::Length::Px(520.0)
    );
    assert_eq!(
        expected.0.get(&hover_target).unwrap().color,
        Color::new(0xdc, 0x26, 0x26, 255)
    );
}

#[test]
fn parallel_small_document_fallback_matches_sequential() {
    let (doc, _) = build_rich_document(4);
    let css = "section { color: #112233; }";
    let expected = resolve_document_styles_with_media(
        &doc,
        Some(css),
        MediaContext::with_viewport(800.0, 600.0),
    );
    let actual = resolve_document_styles_with_media_parallel(
        &doc,
        Some(css),
        MediaContext::with_viewport(800.0, 600.0),
        4,
    );
    assert_eq!(expected, actual);
}
