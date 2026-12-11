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

/// Two levels of identical rows, each holding `count` identical `span.item` cells.
fn document_with_rows(rows: &[(Vec<Attribute>, usize)]) -> (Document, Vec<Vec<NodeId>>) {
    let mut doc = Document::new();
    let html = doc.create_element(Namespace::Html, "html", vec![]);
    let body = doc.create_element(Namespace::Html, "body", vec![]);
    doc.append_child(doc.root(), html);
    doc.append_child(html, body);
    let mut cells = Vec::new();
    for (attributes, count) in rows {
        let row = doc.create_element(Namespace::Html, "div", attributes.clone());
        doc.append_child(body, row);
        let mut row_cells = Vec::new();
        for _ in 0..*count {
            let span = doc.create_element(
                Namespace::Html,
                "span",
                vec![Attribute::new("class", "item")],
            );
            doc.append_child(row, span);
            row_cells.push(span);
        }
        cells.push(row_cells);
    }
    (doc, cells)
}

#[test]
fn equal_parent_styles_share_cells_across_rows() {
    let (doc, rows) = document_with_rows(&[(vec![], 2), (vec![], 2), (vec![], 2)]);
    let collection = collection_with("span.item { color: rgb(1, 2, 3); }");

    crate::cascade::reset_sharing_hits();
    let warm = resolve_full(&doc, &collection, true);
    let hits = crate::cascade::sharing_hits();
    let cold = resolve_full(&doc, &collection, false);

    assert_eq!(warm, cold, "cross-parent sharing must equal a cold pass");
    assert_eq!(
        hits, 7,
        "two rows plus one same-parent and four cross-parent cells reuse"
    );
    for row in &rows {
        for id in row {
            assert_eq!(
                warm.0.get(id).expect("computed style").color,
                Color::new(1, 2, 3, 255)
            );
        }
    }
}

#[test]
fn equal_ancestor_chains_reuse_descendant_selector_results() {
    // `body .item` depends on an ancestor but only reads ancestor tags and
    // attributes, so equal ancestor chains let cross-parent sharing skip its
    // re-evaluation while still matching a cold pass.
    let (doc, rows) = document_with_rows(&[(vec![], 2), (vec![], 2)]);
    let collection = collection_with("body .item { color: rgb(3, 4, 5); }");

    crate::cascade::reset_sharing_hits();
    let warm = resolve_full(&doc, &collection, true);
    let hits = crate::cascade::sharing_hits();
    let cold = resolve_full(&doc, &collection, false);

    assert_eq!(
        warm, cold,
        "the ancestor-key shortcut must match a cold pass"
    );
    assert!(hits >= 3, "the shortcut must still exercise sharing");
    for row in &rows {
        for id in row {
            assert_eq!(
                warm.0.get(id).expect("computed style").color,
                Color::new(3, 4, 5, 255)
            );
        }
    }
}

#[test]
fn subject_language_revalidation_uses_ancestor_lang() {
    // Same parent style, same subject attributes, but different ancestor `lang`:
    // a subject `:lang(en)` selector must not reuse the other row's record.
    let (doc, rows) = document_with_rows(&[
        (vec![Attribute::new("lang", "en")], 2),
        (vec![Attribute::new("lang", "fr")], 2),
    ]);
    let collection = collection_with(
        "span.item:lang(en) { color: rgb(7, 0, 0); } \
         span.item { color: rgb(0, 7, 0); }",
    );

    crate::cascade::reset_sharing_hits();
    let warm = resolve_full(&doc, &collection, true);
    let cold = resolve_full(&doc, &collection, false);

    assert_eq!(warm, cold, "ancestor lang must be revalidated");
    assert_eq!(
        warm.0.get(&rows[0][0]).expect("en cell").color,
        Color::new(7, 0, 0, 255)
    );
    assert_eq!(
        warm.0.get(&rows[1][0]).expect("fr cell").color,
        Color::new(0, 7, 0, 255)
    );
}

#[test]
fn different_parent_styles_block_cross_parent_sharing() {
    let (doc, rows) = document_with_rows(&[
        (vec![Attribute::new("class", "a")], 2),
        (vec![Attribute::new("class", "b")], 2),
    ]);
    let collection = collection_with(
        ".a { color: rgb(1, 0, 0); } .b { color: rgb(0, 0, 1); } \
         span.item { color: inherit; }",
    );

    crate::cascade::reset_sharing_hits();
    let warm = resolve_full(&doc, &collection, true);
    let hits = crate::cascade::sharing_hits();
    let cold = resolve_full(&doc, &collection, false);

    assert_eq!(warm, cold, "inheritance must match a cold pass");
    assert_eq!(hits, 2, "only the two same-parent cells may share");
    assert_eq!(
        warm.0.get(&rows[0][0]).expect("red cell").color,
        Color::new(1, 0, 0, 255)
    );
    assert_eq!(
        warm.0.get(&rows[1][0]).expect("blue cell").color,
        Color::new(0, 0, 1, 255)
    );
}

#[test]
fn pruned_ancestor_selectors_are_revalidated_for_cross_parent_sharing() {
    // `muted` changes the span's color but not the row's own computed style, so
    // both parents keep the same style key. The non-muted row's candidate list
    // prunes `.muted span`; the union revalidation must still see it in the
    // muted record and refuse to reuse that record.
    let (doc, rows) =
        document_with_rows(&[(vec![Attribute::new("class", "muted")], 2), (vec![], 2)]);
    let collection = collection_with(
        ".muted span.item { color: rgb(9, 0, 0); } span.item { color: rgb(1, 2, 3); }",
    );

    crate::cascade::reset_sharing_hits();
    let warm = resolve_full(&doc, &collection, true);
    let cold = resolve_full(&doc, &collection, false);

    assert_eq!(warm, cold, "the pruned selector must block the reuse");
    assert_eq!(
        warm.0.get(&rows[0][0]).expect("muted cell").color,
        Color::new(9, 0, 0, 255)
    );
    assert_eq!(
        warm.0.get(&rows[1][0]).expect("plain cell").color,
        Color::new(1, 2, 3, 255)
    );
}

#[test]
fn positional_pseudos_are_revalidated_across_parents() {
    let (doc, rows) = document_with_rows(&[(vec![], 2), (vec![], 2)]);
    let collection = collection_with(
        "span.item:nth-child(2) { color: rgb(2, 0, 0); } span.item { color: rgb(0, 2, 0); }",
    );

    crate::cascade::reset_sharing_hits();
    let warm = resolve_full(&doc, &collection, true);
    let cold = resolve_full(&doc, &collection, false);

    assert_eq!(warm, cold, "positional results must match a cold pass");
    for row in &rows {
        assert_eq!(
            warm.0.get(&row[0]).expect("first cell").color,
            Color::new(0, 2, 0, 255),
            "first cell of every row shares the position-1 record"
        );
        assert_eq!(
            warm.0.get(&row[1]).expect("second cell").color,
            Color::new(2, 0, 0, 255),
            "second cell of every row shares the position-2 record"
        );
    }
}

#[test]
fn ancestor_positional_pseudos_are_revalidated_across_parents() {
    // The positional pseudo-class sits on the row (ancestor), not the cell:
    // identical cells in different rows must not share when `:nth-child` on
    // the row makes the selector match only some of them (Selectors 4 §6.4).
    let (doc, rows) = document_with_rows(&[(vec![], 1), (vec![], 1), (vec![], 1)]);
    let collection = collection_with(
        "div:nth-child(2n) span.item { color: rgb(2, 0, 0); } \
         span.item { color: rgb(0, 2, 0); }",
    );

    crate::cascade::reset_sharing_hits();
    let warm = resolve_full(&doc, &collection, true);
    let cold = resolve_full(&doc, &collection, false);

    assert_eq!(
        warm, cold,
        "ancestor-positional results must match a cold pass"
    );
    assert_eq!(
        warm.0.get(&rows[0][0]).expect("first row cell").color,
        Color::new(0, 2, 0, 255)
    );
    assert_eq!(
        warm.0.get(&rows[1][0]).expect("second row cell").color,
        Color::new(2, 0, 0, 255),
        "the even row's cell must not reuse the odd row's record"
    );
    assert_eq!(
        warm.0.get(&rows[2][0]).expect("third row cell").color,
        Color::new(0, 2, 0, 255)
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
