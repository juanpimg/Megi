//! Style-cache-key tests: the key must identify the winning declarations, not their text.

use super::super::*;
use crate::properties::Color;
use megi_core::{Attribute, Namespace};

use super::tests::collection_with;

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
    let cascaded = matched_map(&decls, 0);

    assert_ne!(
        style_cache_key(p1, &cascaded, false, false),
        style_cache_key(p2, &cascaded, false, false),
        "distinct parent keys must never produce the same style-cache key"
    );
}

/// Inline `style="..."` declarations are memoised per pass and now feed the style cache,
/// so the *value* of an inline winner is part of the cache-key identity: every inline
/// winner shares the synthetic inline `source_order`, and only the value separates
/// `style="color: red"` from `style="color: blue"` on otherwise identical elements.
#[test]
fn inline_winner_values_are_part_of_the_cache_key_identity() {
    let parent = 0x1234_5678_9abc_def0_0fed_cba9_8765_4321u128;
    const INLINE_SOURCE_ORDER: u32 = 10_000;
    let red_decls = parse_inline_style("color:red");
    let blue_decls = parse_inline_style("color:blue");
    let red = matched_map(&red_decls, INLINE_SOURCE_ORDER);
    let blue = matched_map(&blue_decls, INLINE_SOURCE_ORDER);

    assert_ne!(
        style_cache_key(parent, &red, false, true),
        style_cache_key(parent, &blue, false, true),
        "inline winners with different values must never share a cached style"
    );
    assert_eq!(
        style_cache_key(parent, &red, false, false),
        style_cache_key(parent, &blue, false, false),
        "positional identity alone cannot separate inline winners; that is why the \
value is hashed for inline-declaration keys"
    );
}

/// Four elements share one author rule and differ only in their inline `style` value;
/// repeated inline styles are memoised and shared, but a cached `ComputedStyle` of one
/// group must never leak into the other (the cache is live from the second repeat on).
#[test]
fn repeated_inline_styles_share_work_without_aliasing_colors() {
    let mut doc = Document::new();
    let html = doc.create_element(Namespace::Html, "html", vec![]);
    let body = doc.create_element(Namespace::Html, "body", vec![]);
    doc.append_child(doc.root(), html);
    doc.append_child(html, body);
    let mut chips = Vec::new();
    for color in ["red", "blue", "red", "red"] {
        let style = format!("color: {color}");
        let chip = doc.create_element(
            Namespace::Html,
            "div",
            vec![
                Attribute::new("class", "chip"),
                Attribute::new("style", style),
            ],
        );
        doc.append_child(body, chip);
        chips.push(chip);
    }
    let collection = collection_with(".chip { display: block; padding: 2px; }");
    let (styles, _pseudos) = resolve_document_styles_from_collection(&doc, &collection);

    let expected = [Color::RED, Color::BLUE, Color::RED, Color::RED];
    for (node_id, color) in chips.iter().zip(expected) {
        let style = styles.get(node_id).expect("computed style");
        assert_eq!(
            style.color, color,
            "inline color must not be shared across groups"
        );
        assert_eq!(style.display, crate::properties::Display::Block);
    }
}

/// Builds the cascade-winner map for `decls` as if they all came from rule `source_order`.
fn matched_map<'a>(
    decls: &'a [crate::rule::Declaration],
    source_order: u32,
) -> std::collections::HashMap<&'a str, MatchedDeclaration<'a>, FastBuildHasher> {
    let mut cascaded: std::collections::HashMap<&'a str, MatchedDeclaration<'a>, FastBuildHasher> =
        std::collections::HashMap::with_hasher(FastBuildHasher);
    for (declaration_order, declaration) in decls.iter().enumerate() {
        cascaded.insert(
            declaration.name.as_str(),
            MatchedDeclaration {
                declaration,
                origin_importance: CascadeOriginImportance::AuthorNormal,
                layer_rank: UNLAYERED_LAYER,
                specificity: Specificity::ZERO,
                source_order,
                declaration_order: declaration_order as u32,
            },
        );
    }
    cascaded
}

/// The style-cache key identifies the *winning declarations*, not their text: two elements
/// that won the same declaration of the same rule share one key (that is what makes the
/// cache hit at all on flat real-world DOMs), while the same property/value coming from a
/// different rule or position must not alias it.
#[test]
fn test_style_cache_key_identifies_the_winning_declaration() {
    let decls = parse_inline_style("color:red;display:block");
    let parent = 0x1234_5678_9abc_def0_0fed_cba9_8765_4321u128;

    let first = matched_map(&decls, 7);
    let same = matched_map(&decls, 7);
    assert_eq!(
        style_cache_key(parent, &first, false, false),
        style_cache_key(parent, &same, false, false),
        "the same winners must produce the same key on every element"
    );

    let other_rule = matched_map(&decls, 8);
    assert_ne!(
        style_cache_key(parent, &first, false, false),
        style_cache_key(parent, &other_rule, false, false),
        "the same text from a different rule must not alias another rule's key"
    );

    // A different position inside the rule is a different declaration as well.
    let mut shifted = first.clone();
    if let Some(matched) = shifted.get_mut("color") {
        matched.declaration_order += 2;
    }
    assert_ne!(
        style_cache_key(parent, &first, false, false),
        style_cache_key(parent, &shifted, false, false),
        "declaration position inside the rule is part of the identity"
    );

    // Provenance of `max-width` (UA vs author) still separates keys (#2247).
    assert_ne!(
        style_cache_key(parent, &first, false, false),
        style_cache_key(parent, &first, true, false)
    );
}
