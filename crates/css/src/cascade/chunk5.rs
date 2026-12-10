//! Sized submodule of the parent facade (verbatim move).

#[allow(unused_imports)]
use super::*;

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::properties::{BorderStyle, Color, ComputedStyle};
    use crate::rule::Declaration;
    use megi_core::{Attribute, Namespace};

    fn collection_with(author_css: &str) -> StyleCollection {
        let mut collection = crate::user_agent::create_user_agent_style_collection();
        collection.add_css(author_css, Origin::Author);
        collection
    }

    fn element_ids(doc: &Document) -> Vec<NodeId> {
        let mut ids = Vec::new();
        let mut stack = Vec::new();
        let mut child = doc.node(doc.root()).first_child;
        while let Some(child_id) = child {
            stack.push(child_id);
            child = doc.node(child_id).next_sibling;
        }
        while let Some(node_id) = stack.pop() {
            if doc.node(node_id).as_element().is_some() {
                ids.push(node_id);
            }
            let mut child = doc.node(node_id).last_child;
            while let Some(child_id) = child {
                stack.push(child_id);
                child = doc.node(child_id).prev_sibling;
            }
        }
        ids
    }

    fn expanded_inline(doc: &Document, node_id: NodeId) -> Option<Vec<Declaration>> {
        let element = doc.node(node_id).as_element()?;
        element.get_attribute("style").map(parse_inline_style)
    }

    /// Every `(rule, selector)` pair: the unindexed reference behaviour.
    fn all_candidates(collection: &StyleCollection) -> Vec<Candidate> {
        let mut candidates = Vec::new();
        for (rule_index, rule) in collection.rules.iter().enumerate() {
            for selector_index in 0..rule.selectors.selectors.len() {
                candidates.push(Candidate {
                    rule: rule_index as u32,
                    selector: selector_index as u32,
                    ancestor_mask: 0,
                    risk: rule.selectors.selectors[selector_index].sharing_risk(),
                });
            }
        }
        candidates
    }

    fn resolve_with_candidates(
        doc: &Document,
        collection: &StyleCollection,
        all: &[Candidate],
    ) -> HashMap<NodeId, ComputedStyle> {
        let mut styles = HashMap::new();
        for node_id in element_ids(doc) {
            let inline_declarations = expanded_inline(doc, node_id);
            let cascaded = resolve_cascaded_properties_from_candidates(
                doc,
                node_id,
                collection,
                inline_declarations.as_deref(),
                all,
            );
            let parent_style = doc.node(node_id).parent.and_then(|p| styles.get(&p));
            let root_style = document_element_id(doc).and_then(|element| styles.get(&element));
            let computed = ComputedStyle::compute(&cascaded, parent_style, root_style);
            styles.insert(node_id, computed);
        }
        styles
    }

    fn resolve_indexed(
        doc: &Document,
        collection: &StyleCollection,
    ) -> HashMap<NodeId, ComputedStyle> {
        let mut styles = HashMap::new();
        let mut candidates = Vec::new();
        for node_id in element_ids(doc) {
            let inline_declarations = expanded_inline(doc, node_id);
            collection.candidate_selectors(doc, node_id, &mut candidates);
            let cascaded = resolve_cascaded_properties_from_candidates(
                doc,
                node_id,
                collection,
                inline_declarations.as_deref(),
                &candidates,
            );
            let parent_style = doc.node(node_id).parent.and_then(|p| styles.get(&p));
            let root_style = document_element_id(doc).and_then(|element| styles.get(&element));
            let computed = ComputedStyle::compute(&cascaded, parent_style, root_style);
            styles.insert(node_id, computed);
        }
        styles
    }

    fn resolve_bruteforce(
        doc: &Document,
        collection: &StyleCollection,
    ) -> HashMap<NodeId, ComputedStyle> {
        resolve_with_candidates(doc, collection, &all_candidates(collection))
    }

    /// Document with ids, classes, child/sibling structure and inline styles.
    fn build_document() -> Document {
        let mut doc = Document::new();
        let html = doc.create_element(Namespace::Html, "html", vec![]);
        let body = doc.create_element(Namespace::Html, "body", vec![]);
        let section = doc.create_element(Namespace::Html, "section", vec![]);
        let target = doc.create_element(
            Namespace::Html,
            "div",
            vec![
                Attribute::new("id", "target"),
                Attribute::new("class", "a b"),
                Attribute::new("data-role", "note"),
            ],
        );
        let span1 = doc.create_element(Namespace::Html, "span", vec![Attribute::new("class", "a")]);
        let span2 = doc.create_element(
            Namespace::Html,
            "span",
            vec![
                Attribute::new("class", "b"),
                Attribute::new("style", "color: red !important; margin-block: 3px;"),
            ],
        );
        let p = doc.create_element(Namespace::Html, "p", vec![Attribute::new("class", "a")]);
        let list = doc.create_element(Namespace::Html, "ul", vec![]);
        let item = doc.create_element(Namespace::Html, "li", vec![]);
        doc.append_child(doc.root(), html);
        doc.append_child(html, body);
        doc.append_child(body, section);
        doc.append_child(body, target);
        doc.append_child(target, span1);
        doc.append_child(target, span2);
        doc.append_child(target, p);
        doc.append_child(body, list);
        doc.append_child(list, item);
        doc
    }

    #[test]
    fn test_rule_index_matches_unindexed_cascade() {
        // Several rule orders and selector shapes: id/class/tag/universal, combinators,
        // selector lists, functional pseudo-classes (slow bucket) and shorthand expansion.
        let sheets = [
            "div { color: red; } .a { color: green; } #target { color: blue; }",
            "#target { color: blue; } div { color: red; } .a { color: green; }",
            ".a { color: green; } #target { color: blue; } div { color: red; }",
            "span, .a { font-weight: bold; } div > span { color: teal; } * { font-style: italic; }",
            "div:is(.a, #target) { color: purple; } div:not(.a) { opacity: 0.5; } \
             section:has(> p) { color: orange; }",
            "p ~ span { color: maroon; } div span { padding-left: 1px; } \
             [data-role=\"note\"] { margin-top: 2px; }",
            "div.a { border: 1px solid red; } div { border-top: none; } \
             span.a { margin: 1px 2px; } li { color: rgb(1, 2, 3); }",
            "body * { outline: 0; } html body section > div { font-size: 20px; }",
        ];
        for css in sheets {
            let doc = build_document();
            let collection = collection_with(css);
            let indexed = resolve_indexed(&doc, &collection);
            let bruteforce = resolve_bruteforce(&doc, &collection);
            assert_eq!(
                indexed.len(),
                bruteforce.len(),
                "element count differs for css: {css}"
            );
            for (node_id, expected) in &bruteforce {
                let actual = indexed.get(node_id).expect("indexed style");
                assert_eq!(
                    actual, expected,
                    "indexed cascade differs for node {node_id:?} with css: {css}"
                );
            }
            // The public end-to-end API must also agree with the brute-force reference.
            let public = resolve_document_styles(&doc, Some(css));
            assert_eq!(
                public.len(),
                bruteforce.len(),
                "public element count differs for css: {css}"
            );
            for (node_id, expected) in &bruteforce {
                assert_eq!(
                    public.get(node_id).expect("public style"),
                    expected,
                    "public cascade differs for node {node_id:?} with css: {css}"
                );
            }
        }
    }

    #[test]
    fn test_rule_index_source_order_and_specificity_preserved() {
        let doc = build_document();
        let target = doc
            .node(doc.root())
            .first_child
            .and_then(|html| doc.node(html).first_child)
            .and_then(|body| doc.node(body).first_child)
            .and_then(|section| doc.node(section).next_sibling)
            .expect("target div");

        // Lower specificity tag rule after a higher specificity class rule must lose.
        let collection = collection_with(".a { color: green; } div { color: red; }");
        let styles = resolve_indexed(&doc, &collection);
        assert_eq!(styles.get(&target).expect("style").color, Color::GREEN);

        // Later rule with equal specificity wins.
        let collection = collection_with("div { color: red; } div { color: blue; }");
        let styles = resolve_indexed(&doc, &collection);
        assert_eq!(styles.get(&target).expect("style").color, Color::BLUE);
    }

    #[test]
    fn shadow_stylesheet_matches_with_its_origin() {
        let mut doc = Document::new();
        let html = doc.create_element(Namespace::Html, "html", vec![]);
        doc.append_child(doc.root(), html);
        let host = doc.create_element(Namespace::Html, "div", vec![]);
        doc.append_child(html, host);
        let root = doc
            .attach_shadow(host, megi_core::ShadowRootMode::Open)
            .unwrap();
        let slot = doc.create_element(Namespace::Html, "slot", vec![]);
        doc.append_child(root, slot);
        let span = doc.create_element(Namespace::Html, "span", vec![]);
        doc.append_child(host, span);
        // Requests a slot nobody provides, so it is not distributed.
        let unslotted = doc.create_element(
            Namespace::Html,
            "i",
            vec![Attribute::new("slot", "missing")],
        );
        doc.append_child(host, unslotted);
        // Outside the shadow tree entirely.
        let outside = doc.create_element(Namespace::Html, "div", vec![]);
        doc.append_child(html, outside);

        let sheet = crate::parser::parse_stylesheet(
            ":host { color: red; } ::slotted(span) { color: green; } \
             div { color: blue; } i { color: green; }",
        );
        let mut collection = StyleCollection::new();
        collection.add_stylesheet_with_shadow(
            &sheet,
            Origin::Author,
            crate::selector::ShadowContext {
                host: Some(host),
                slot: Some(slot),
            },
        );
        let styles = resolve_bruteforce(&doc, &collection);
        assert_eq!(styles.get(&host).expect("host style").color, Color::RED);
        assert_eq!(styles.get(&span).expect("span style").color, Color::GREEN);
        // CSS Scoping Level 1 §3: the tree's rules do not leak into the
        // document, nor reach undistributed light children.
        assert_ne!(
            styles.get(&outside).expect("outside style").color,
            Color::BLUE
        );
        assert_ne!(
            styles.get(&unslotted).expect("unslotted style").color,
            Color::GREEN
        );

        // The same sheet without a shadow origin matches neither rule.
        let mut plain = StyleCollection::new();
        plain.add_stylesheet(&sheet, Origin::Author);
        let styles = resolve_bruteforce(&doc, &plain);
        assert_ne!(styles.get(&host).expect("host style").color, Color::RED);
        assert_ne!(styles.get(&span).expect("span style").color, Color::GREEN);
    }

    #[test]
    fn test_rule_index_prunes_and_keeps_slow_selectors() {
        let mut collection = StyleCollection::new();
        collection.add_css(
            "div.hit { color: red; } span.miss { color: blue; } unknown { color: green; } \
             * { margin: 0; } div:is(.hit) { padding: 0; }",
            Origin::Author,
        );
        let mut doc = Document::new();
        let body = doc.create_element(Namespace::Html, "body", vec![]);
        let div = doc.create_element(Namespace::Html, "div", vec![Attribute::new("class", "hit")]);
        doc.append_child(doc.root(), body);
        doc.append_child(body, div);

        let mut candidates = Vec::new();
        collection.candidate_selectors(&doc, div, &mut candidates);
        let total: usize = collection
            .rules
            .iter()
            .map(|rule| rule.selectors.selectors.len())
            .sum();
        assert!(candidates.len() < total, "the index must prune candidates");
        // div.hit (class bucket), the slow `*` selector and `div:is(.hit)` (tag bucket).
        assert_eq!(candidates.len(), 3);
        let names: Vec<&str> = candidates
            .iter()
            .map(|candidate| {
                collection.rules[candidate.rule as usize]
                    .selectors
                    .selectors[candidate.selector as usize]
                    .compounds
                    .last()
                    .and_then(|(compound, _)| compound.classes.first())
                    .map_or("*", String::as_str)
            })
            .collect();
        assert!(names.contains(&"hit"));
        assert!(!names.contains(&"miss"));

        // The indexed and brute-force results still agree.
        assert_eq!(
            resolve_indexed(&doc, &collection),
            resolve_bruteforce(&doc, &collection)
        );
    }

    #[test]
    fn test_stale_index_falls_back_to_brute_force() {
        let mut collection = StyleCollection::new();
        collection.add_css("div { color: red; }", Origin::Author);
        // Mutate the public `rules` vector directly, bypassing index maintenance.
        collection.rules.push(CompiledRule {
            selectors: parse_selectors("div"),
            declarations: vec![Declaration {
                name: "color".to_string(),
                value: Vec::new(),
                important: false,
                raw_value: "blue".to_string(),
            }],
            origin: Origin::Author,
            source_order: 99,
            layer_rank: UNLAYERED_LAYER,
            shadow: None,
        });

        let mut doc = Document::new();
        let body = doc.create_element(Namespace::Html, "body", vec![]);
        let div = doc.create_element(Namespace::Html, "div", vec![]);
        doc.append_child(doc.root(), body);
        doc.append_child(body, div);

        let indexed = resolve_indexed(&doc, &collection);
        let bruteforce = resolve_bruteforce(&doc, &collection);
        assert_eq!(indexed, bruteforce);
        // The directly-appended rule has the highest source order and must win.
        assert_eq!(indexed.get(&div).expect("style").color, Color::BLUE);
    }

    #[test]
    fn outline_shorthand_and_longhands_compute() {
        // CSS UI 4 §3: `outline` is a `<'outline-color'> || <'outline-style'> ||
        // <'outline-width'>` shorthand; longhands reset the width to zero when the
        // style is `none` and `auto` is the native focus ring (painted solid here).
        let mut doc = Document::new();
        let body = doc.create_element(Namespace::Html, "body", vec![]);
        let shorthand = doc.create_element(
            Namespace::Html,
            "div",
            vec![Attribute::new("id", "shorthand")],
        );
        let longhands = doc.create_element(
            Namespace::Html,
            "div",
            vec![Attribute::new("id", "longhands")],
        );
        let auto = doc.create_element(Namespace::Html, "div", vec![Attribute::new("id", "auto")]);
        let no_style = doc.create_element(
            Namespace::Html,
            "div",
            vec![Attribute::new("id", "no-style")],
        );
        doc.append_child(doc.root(), body);
        doc.append_child(body, shorthand);
        doc.append_child(body, longhands);
        doc.append_child(body, auto);
        doc.append_child(body, no_style);
        let collection = collection_with(
            "#shorthand { outline: 2px solid rgb(1, 2, 3); } \
             #longhands { outline: 1px solid red; outline-style: dashed; \
                           outline-width: 4px; outline-color: blue; outline-offset: -3px; } \
             #auto { color: rgb(0, 128, 0); outline: auto; } \
             #no-style { outline-width: 9px; }",
        );
        let styles = resolve_indexed(&doc, &collection);

        let style = styles.get(&shorthand).expect("shorthand style");
        assert_eq!(style.outline_style, BorderStyle::Solid);
        assert_eq!(style.outline_width, 2.0);
        assert_eq!(style.outline_color, Color::new(1, 2, 3, 255));
        assert_eq!(style.outline_offset, 0.0);

        let style = styles.get(&longhands).expect("longhand style");
        assert_eq!(style.outline_style, BorderStyle::Dashed);
        assert_eq!(style.outline_width, 4.0);
        assert_eq!(style.outline_color, Color::BLUE);
        assert_eq!(style.outline_offset, -3.0);

        // `outline: auto` must keep the focus ring: solid, medium width, currentcolor.
        let style = styles.get(&auto).expect("auto style");
        assert_eq!(style.outline_style, BorderStyle::Solid);
        assert_eq!(style.outline_width, 3.0);
        assert_eq!(style.outline_color, Color::new(0, 128, 0, 255));

        // A width without a style computes to zero (CSS UI 4 §3.3).
        let style = styles.get(&no_style).expect("no-style style");
        assert_eq!(style.outline_style, BorderStyle::None);
        assert_eq!(style.outline_width, 0.0);
        assert_eq!(style.outline_color, style.color);
    }

    #[test]
    fn outline_longhands_honour_css_wide_keywords() {
        // `outline-*` is not inherited, so an explicit `inherit` copies the parent's
        // ring, while `initial` computes the initial (non-painting) ring: the width
        // is zero when the style is `none`, and an omitted colour is `currentcolor`.
        let mut doc = Document::new();
        let body = doc.create_element(Namespace::Html, "body", vec![]);
        let parent =
            doc.create_element(Namespace::Html, "div", vec![Attribute::new("id", "parent")]);
        let child_inherit = doc.create_element(
            Namespace::Html,
            "span",
            vec![Attribute::new("id", "child-inherit")],
        );
        let child_initial = doc.create_element(
            Namespace::Html,
            "span",
            vec![Attribute::new("id", "child-initial")],
        );
        doc.append_child(doc.root(), body);
        doc.append_child(body, parent);
        doc.append_child(parent, child_inherit);
        doc.append_child(parent, child_initial);
        let collection = collection_with(
            "#parent { outline: 3px dotted rgb(10, 20, 30); outline-offset: 2px; } \
             #child-inherit { outline-style: inherit; outline-width: inherit; \
                              outline-color: inherit; outline-offset: inherit; } \
             #child-initial { outline: 5px solid red; outline-offset: 7px; \
                              outline-style: initial; outline-width: initial; \
                              outline-color: initial; outline-offset: initial; }",
        );
        let styles = resolve_indexed(&doc, &collection);

        let style = styles.get(&child_inherit).expect("inherited style");
        assert_eq!(style.outline_style, BorderStyle::Dotted);
        assert_eq!(style.outline_width, 3.0);
        assert_eq!(style.outline_color, Color::new(10, 20, 30, 255));
        assert_eq!(style.outline_offset, 2.0);

        let style = styles.get(&child_initial).expect("initial style");
        assert_eq!(style.outline_style, BorderStyle::None);
        assert_eq!(style.outline_width, 0.0);
        assert_eq!(style.outline_color, style.color);
        assert_eq!(style.outline_offset, 0.0);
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

    #[path = "tests_more.rs"]
    mod more;

    #[path = "sharing_tests.rs"]
    mod sharing;
}
