//! Style-sharing tests: reuse must be observable, input-sensitive and
//! observationally identical to a cold pass.

use super::*;

fn resolve_full(
    doc: &Document,
    collection: &StyleCollection,
    use_cache: bool,
) -> (HashMap<NodeId, ComputedStyle>, crate::cascade::PseudoStyles) {
    crate::cascade::resolve_document_styles_from_collection_inner_with_cache(
        doc, collection, true, use_cache,
    )
}

fn document_with_spans(classes: &[Option<&str>]) -> (Document, Vec<NodeId>) {
    let mut doc = Document::new();
    let html = doc.create_element(Namespace::Html, "html", vec![]);
    let body = doc.create_element(Namespace::Html, "body", vec![]);
    doc.append_child(doc.root(), html);
    doc.append_child(html, body);
    let mut ids = Vec::new();
    for class in classes {
        let attributes = class
            .map(|class| vec![Attribute::new("class", class)])
            .unwrap_or_default();
        let span = doc.create_element(Namespace::Html, "span", attributes);
        doc.append_child(body, span);
        ids.push(span);
    }
    (doc, ids)
}

#[test]
fn identical_siblings_reuse_one_computed_record() {
    let (doc, ids) = document_with_spans(&[Some("item"), Some("item"), Some("item"), Some("item")]);
    let collection = collection_with("span.item { color: rgb(1, 2, 3); }");

    crate::cascade::reset_sharing_hits();
    let (styles, _) = resolve_full(&doc, &collection, true);

    assert_eq!(
        crate::cascade::sharing_hits(),
        3,
        "the first span resolves cold; the three identical siblings reuse its record"
    );
    for id in &ids {
        assert_eq!(
            styles.get(id).expect("computed style").color,
            Color::new(1, 2, 3, 255)
        );
    }
}

#[test]
fn different_classes_do_not_share() {
    let (doc, ids) = document_with_spans(&[Some("a"), Some("b")]);
    let collection = collection_with(".a { color: red; } .b { color: blue; }");

    crate::cascade::reset_sharing_hits();
    let (styles, _) = resolve_full(&doc, &collection, true);

    assert_eq!(
        crate::cascade::sharing_hits(),
        0,
        "elements with different selector-relevant attributes must never share"
    );
    assert_eq!(styles.get(&ids[0]).expect("style a").color, Color::RED);
    assert_ne!(
        styles.get(&ids[0]).expect("style a").color,
        styles.get(&ids[1]).expect("style b").color
    );
}

#[test]
fn differing_context_selector_results_block_sharing() {
    // Identical attributes, but one span has a text child: `:empty` differs, so the
    // context-dependent selector must veto the reuse.
    let (mut doc, ids) = document_with_spans(&[None, None]);
    doc.append_text(ids[1], "filled");
    let collection = collection_with("span:empty { color: red; } span { color: blue; }");

    crate::cascade::reset_sharing_hits();
    let warm = resolve_full(&doc, &collection, true);

    assert_eq!(
        crate::cascade::sharing_hits(),
        0,
        "a context-dependent selector with different results blocks reuse"
    );
    let cold = resolve_full(&doc, &collection, false);
    assert_eq!(warm, cold, "the fallback must equal a cold pass");
}

#[test]
fn host_interaction_state_blocks_sharing() {
    // Same attributes, but only the second span is hovered: the state mask is the
    // only input that differs, so sharing must be refused.
    let (doc, ids) = document_with_spans(&[None, None]);
    let collection = collection_with("span { color: blue; } span:hover { color: red; }");
    let state = crate::state::StateContext {
        hovered: Some(ids[1]),
        ..crate::state::StateContext::new()
    };

    crate::cascade::reset_sharing_hits();
    let (styles, _) = crate::state::with_state(state, || resolve_full(&doc, &collection, true));

    assert_eq!(crate::cascade::sharing_hits(), 0);
    assert_eq!(styles.get(&ids[1]).expect("hovered").color, Color::RED);
    assert_ne!(
        styles.get(&ids[0]).expect("plain").color,
        styles.get(&ids[1]).expect("hovered").color
    );
}

/// Document with sibling groups, text children, inline styles and attributes that
/// structural / relational / language selectors read.
fn rich_document() -> Document {
    let mut doc = Document::new();
    let html = doc.create_element(Namespace::Html, "html", vec![Attribute::new("lang", "en")]);
    let body = doc.create_element(Namespace::Html, "body", vec![]);
    doc.append_child(doc.root(), html);
    doc.append_child(html, body);

    let section = doc.create_element(
        Namespace::Html,
        "section",
        vec![Attribute::new("id", "main")],
    );
    doc.append_child(body, section);
    for text in ["one", "two", "three"] {
        let p = doc.create_element(Namespace::Html, "p", vec![Attribute::new("class", "para")]);
        doc.append_text(p, text);
        doc.append_child(section, p);
    }

    let list = doc.create_element(Namespace::Html, "ul", vec![]);
    doc.append_child(section, list);
    for _ in 0..3 {
        let li = doc.create_element(Namespace::Html, "li", vec![Attribute::new("class", "item")]);
        doc.append_text(li, "x");
        doc.append_child(list, li);
    }

    let wrap = doc.create_element(
        Namespace::Html,
        "div",
        vec![Attribute::new("class", "wrap")],
    );
    doc.append_child(section, wrap);
    for _ in 0..3 {
        let span = doc.create_element(
            Namespace::Html,
            "span",
            vec![Attribute::new("class", "tag")],
        );
        doc.append_child(wrap, span);
    }
    let styled = doc.create_element(
        Namespace::Html,
        "span",
        vec![
            Attribute::new("class", "tag"),
            Attribute::new("style", "color: rgb(9, 8, 7)"),
        ],
    );
    doc.append_child(wrap, styled);
    doc
}

#[test]
fn sharing_matches_a_cold_pass() {
    let sheets = [
        "body span { letter-spacing: 2px; } span.tag { color: green; }",
        "p.para + p { margin-top: 2px; } p:first-child { font-weight: bold; } \
         p:nth-child(2n) { padding-left: 1px; }",
        "p:empty { color: red; } section:has(p) { border-top: 1px solid red; } \
         :lang(en) { text-transform: uppercase; }",
        "li.item { color: green; } li:last-of-type { color: blue; } \
         li:nth-last-child(2) { opacity: 0.5; }",
        ".wrap > span:first-of-type { word-spacing: 3px; } \
         .wrap span + span { margin-left: 1px; }",
        "[lang] span { outline-width: 1px; } span[class~=tag] { text-indent: 4px; }",
    ];
    let mut total_hits = 0;
    for css in sheets {
        let doc = rich_document();
        let collection = collection_with(css);

        crate::cascade::reset_sharing_hits();
        let warm = resolve_full(&doc, &collection, true);
        total_hits += crate::cascade::sharing_hits();
        let cold = resolve_full(&doc, &collection, false);

        assert_eq!(
            warm, cold,
            "sharing must be observationally identical to a cold pass for `{css}`"
        );
    }
    assert!(
        total_hits > 0,
        "the equivalence check must actually exercise the sharing path"
    );
}
