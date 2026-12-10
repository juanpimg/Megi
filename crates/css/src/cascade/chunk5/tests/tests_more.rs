//! Remaining index/cascade tests, split out to keep `chunk5.rs` inside the line budget.

use super::*;

#[test]
fn uppercase_inline_property_names_apply() {
    let mut doc = build_document();
    let target = doc.get_element_by_id("target").expect("target");
    doc.node_mut(target)
        .as_element_mut()
        .expect("element")
        .set_attribute(Attribute::new("style", "COLOR: rgb(255, 0, 0)"), true);
    let collection = collection_with("");
    let styles = resolve_indexed(&doc, &collection);
    let style = styles.get(&target).expect("computed style");
    assert_eq!(
        style.color,
        Color::new(255, 0, 0, 255),
        "COLOR is the color property"
    );
}
#[test]
fn identical_elements_share_one_style_payload_and_mutate_independently() {
    // The style map has one entry per element. A page with thousands of identically
    // styled cells must keep a single payload, and an animation on one cell must not
    // write through to its siblings (copy-on-write).
    let mut doc = Document::new();
    let html = doc.create_element(Namespace::Html, "html", vec![]);
    let body = doc.create_element(Namespace::Html, "body", vec![]);
    doc.append_child(doc.root(), html);
    doc.append_child(html, body);
    let mut ids = Vec::new();
    for _ in 0..128 {
        let cell = doc.create_element(Namespace::Html, "td", vec![]);
        doc.append_child(body, cell);
        ids.push(cell);
    }
    let collection = collection_with("td { color: rgb(7, 8, 9); }");
    let (mut styles, _) =
        crate::cascade::resolve_document_styles_from_collection(&doc, &collection);

    let expected = Color::new(7, 8, 9, 255);
    for id in &ids {
        assert_eq!(styles.get(id).expect("computed style").color, expected);
    }
    // The first occurrence populates the cache; from the second on all cells share.
    assert!(
        std::sync::Arc::ptr_eq(&styles[&ids[1]].inner, &styles[&ids[2]].inner),
        "identical styles must share one payload"
    );

    styles.get_mut(&ids[0]).expect("first cell").color = Color::new(1, 2, 3, 255);
    assert_eq!(
        styles.get(&ids[1]).expect("second cell").color,
        expected,
        "writing one style must not alias its siblings"
    );
    assert_eq!(
        styles.get(&ids[0]).expect("first cell").color,
        Color::new(1, 2, 3, 255)
    );
}

#[test]
fn keyframes_are_collected_and_last_definition_wins() {
    let collection = collection_with(
        "@keyframes pulse { from { opacity: 0 } to { opacity: 1 } } \
             @keyframes pulse { from { opacity: 0.2 } to { opacity: 1 } } \
             @keyframes other { from { opacity: 0 } to { opacity: 1 } }",
    );
    let rule = collection.keyframes("pulse").expect("pulse keyframes");
    assert_eq!(rule.frames.len(), 2);
    assert_eq!(rule.frames[0].declarations[0].raw_value, "0.2");
    assert!(
        collection.keyframes("Pulse").is_none(),
        "animation names are case-sensitive"
    );
    assert!(collection.keyframes("other").is_some());
}

#[test]
fn type_selectors_match_case_insensitively_through_rule_index() {
    // HTML type selectors are ASCII case-insensitive (Selectors §4). The index must
    // not silently drop `DIV { … }` for a lowercase <div> (issue #1127), or `div` for
    // an uppercase <DIV>. Compare against the unindexed reference path as well.
    for (selector, tag) in [("DIV", "div"), ("div", "DIV")] {
        let mut doc = Document::new();
        let html = doc.create_element(Namespace::Html, "html", vec![]);
        let target = doc.create_element(Namespace::Html, tag, vec![]);
        doc.append_child(doc.root(), html);
        doc.append_child(html, target);

        let collection = collection_with(&format!("{selector} {{ color: rgb(1, 2, 3); }}"));
        let indexed = resolve_indexed(&doc, &collection);
        let bruteforce = resolve_bruteforce(&doc, &collection);
        let expected = Color::new(1, 2, 3, 255);

        assert_eq!(
            indexed.get(&target).expect("indexed style").color,
            expected,
            "indexed path: `{selector}` should match <{tag}>"
        );
        assert_eq!(
            bruteforce.get(&target).expect("bruteforce style").color,
            expected,
            "bruteforce path: `{selector}` should match <{tag}>"
        );
    }
}

#[test]
fn oversized_inline_style_with_multibyte_char_at_cap_does_not_panic() {
    // Regression test for issue #1126: truncating an inline `style` attribute at byte
    // 64*1024 used to slice through a multi-byte code point and panic (remote DoS).
    let prefix = "color: red; ";
    let mut style = String::from(prefix);
    // Pad so the two-byte 'é' starts at byte 65535 and straddles the 65536 cap.
    style.push_str(&" ".repeat(64 * 1024 - prefix.len() - 1));
    style.push('é');
    assert_eq!(style.len(), 64 * 1024 + 1);
    assert!(!style.is_char_boundary(64 * 1024));

    let mut doc = Document::new();
    let html = doc.create_element(Namespace::Html, "html", vec![]);
    let target = doc.create_element(Namespace::Html, "div", vec![Attribute::new("style", style)]);
    doc.append_child(doc.root(), html);
    doc.append_child(html, target);

    // Before the fix this call panicked with "end byte index 65536 is not a char boundary".
    let styles = resolve_document_styles(&doc, None);
    let computed = styles.get(&target).expect("computed style for target");
    assert_eq!(
        computed.color,
        Color::new(255, 0, 0, 255),
        "the declaration before the cap must survive the boundary-safe truncation"
    );
}

#[test]
fn parse_inline_style_handles_four_byte_char_at_cap_and_container_base() {
    let prefix = "container-type: inline-size; width: 320px; color: rgb(12, 34, 56); ";
    let mut style = String::from(prefix);
    style.push_str(&" ".repeat(MAX_INLINE_STYLE_BYTES - prefix.len() - 2));
    style.push('🦀');
    style.push_str("; color: rgb(255, 0, 0);");
    assert!(!style.is_char_boundary(MAX_INLINE_STYLE_BYTES));

    let decls = parse_inline_declarations(&style);
    assert!(
        decls
            .iter()
            .any(|d| d.name == "color" && d.raw_value == "rgb(12, 34, 56)")
    );
    assert!(!decls.iter().any(|d| d.raw_value == "rgb(255, 0, 0)"));

    let mut doc = Document::new();
    let html = doc.create_element(Namespace::Html, "html", vec![]);
    let container =
        doc.create_element(Namespace::Html, "div", vec![Attribute::new("style", style)]);
    let child = doc.create_element(Namespace::Html, "span", vec![]);
    doc.append_child(doc.root(), html);
    doc.append_child(html, container);
    doc.append_child(container, child);

    let css = "@container (min-width: 200px) { span { color: rgb(7, 89, 10); } }";
    let styles = resolve_document_styles_with_viewport(&doc, Some(css), 800.0, 600.0);
    assert_eq!(
        styles.get(&container).expect("container style").color,
        Color::new(12, 34, 56, 255)
    );
    assert_eq!(
        styles.get(&child).expect("child @container style").color,
        Color::new(7, 89, 10, 255)
    );
}

/// CSS 2.2 §11.2: `visibility` is inherited, and the style-resolution cache key
/// must preserve all 128 bits of the parent key. Folding the two halves with XOR
/// (and deriving `high` from `low`) let two distinct parents with the same
/// `lo ^ hi` alias to one cached `ComputedStyle`, which is why Wikipedia rendered
/// blank: a hidden dropdown's style leaked into unrelated article containers.
#[test]
fn test_style_cache_key_must_not_alias_distinct_parent_keys() {
    // Same XOR of halves, different 128-bit parent keys: these currently alias.
    let p1 = 0x1111_1111_1111_1111_2222_2222_2222_2222u128;
    let p2 = 0x2222_2222_2222_2222_1111_1111_1111_1111u128;
    assert_ne!(p1, p2);
    assert_eq!(p1 as u64 ^ (p1 >> 64) as u64, p2 as u64 ^ (p2 >> 64) as u64);

    let decls = parse_inline_style("display:block");
    let cascaded: std::collections::HashMap<String, &crate::rule::Declaration> =
        decls.iter().map(|d| (d.name.clone(), d)).collect();

    assert_ne!(
        style_cache_key(p1, &cascaded, false),
        style_cache_key(p2, &cascaded, false),
        "distinct parent keys must never produce the same style-cache key"
    );
}

#[test]
fn supports_recognises_outline_longhands() {
    // `@supports` may only claim what the engine actually paints.
    let mut doc = Document::new();
    let body = doc.create_element(Namespace::Html, "body", vec![]);
    doc.append_child(doc.root(), body);
    let mut ids = Vec::new();
    for id in ["a", "b", "c", "d", "e"] {
        let target = doc.create_element(Namespace::Html, "div", vec![Attribute::new("id", id)]);
        doc.append_child(body, target);
        ids.push(target);
    }
    let collection = collection_with(
        "@supports (outline: 2px solid red) { #a { color: red } } \
             @supports (outline-style: solid) { #b { color: red } } \
             @supports (outline-color: red) { #c { color: red } } \
             @supports (outline-offset: 2px) { #d { color: red } } \
             @supports (outline-width: thick) { #e { color: red } }",
    );
    let styles = resolve_indexed(&doc, &collection);
    for (index, id) in ids.iter().enumerate() {
        assert_eq!(
            styles.get(id).expect("style").color,
            Color::RED,
            "declaration {} inside @supports should apply",
            index + 1
        );
    }
}
