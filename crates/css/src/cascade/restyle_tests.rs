//! Equivalence and pruning tests for incremental restyle.
//!
//! Every test compares the incrementally updated map against a fresh cold pass: the
//! incremental path must be observationally identical, only cheaper.

use super::*;
use crate::Origin;
use crate::properties::ComputedStyle;
use megi_core::{Attribute, Document, Namespace, NodeId};

fn collection_with(author_css: &str) -> StyleCollection {
    let mut collection = crate::user_agent::create_user_agent_style_collection();
    collection.add_css(author_css, Origin::Author);
    collection
}

fn cold(
    doc: &Document,
    collection: &StyleCollection,
) -> (HashMap<NodeId, ComputedStyle>, PseudoStyles) {
    resolve_document_styles_from_collection(doc, collection)
}

#[derive(Clone, Copy, Debug)]
enum Target {
    One,
    Inner,
    Span,
    Two,
    TwoP,
    SectionP,
}

struct Fixture {
    doc: Document,
    one: NodeId,
    inner: NodeId,
    span: NodeId,
    two: NodeId,
    two_p: NodeId,
    section: NodeId,
    section_p: NodeId,
    text: NodeId,
}

impl Fixture {
    fn node(&self, target: Target) -> NodeId {
        match target {
            Target::One => self.one,
            Target::Inner => self.inner,
            Target::Span => self.span,
            Target::Two => self.two,
            Target::TwoP => self.two_p,
            Target::SectionP => self.section_p,
        }
    }
}

/// body > div#one.a[data-x=1] > (p#id.b, span.b), div#two > p.a, section > (text, p.b)
fn fixture() -> Fixture {
    let mut doc = Document::new();
    let html = doc.create_element(Namespace::Html, "html", vec![]);
    let body = doc.create_element(Namespace::Html, "body", vec![]);
    let one = doc.create_element(
        Namespace::Html,
        "div",
        vec![
            Attribute::new("id", "one"),
            Attribute::new("class", "a"),
            Attribute::new("data-x", "1"),
        ],
    );
    let inner = doc.create_element(
        Namespace::Html,
        "p",
        vec![Attribute::new("id", "id"), Attribute::new("class", "b")],
    );
    let span = doc.create_element(Namespace::Html, "span", vec![Attribute::new("class", "b")]);
    let two = doc.create_element(Namespace::Html, "div", vec![Attribute::new("id", "two")]);
    let two_p = doc.create_element(Namespace::Html, "p", vec![Attribute::new("class", "a")]);
    let section = doc.create_element(Namespace::Html, "section", vec![]);
    let section_p = doc.create_element(Namespace::Html, "p", vec![Attribute::new("class", "b")]);
    doc.append_child(doc.root(), html);
    doc.append_child(html, body);
    doc.append_child(body, one);
    doc.append_child(one, inner);
    doc.append_child(one, span);
    doc.append_child(body, two);
    doc.append_child(two, two_p);
    doc.append_child(body, section);
    doc.append_child(section, section_p);
    let text = doc.append_text(section, "hello").expect("text node");
    Fixture {
        doc,
        one,
        inner,
        span,
        two,
        two_p,
        section,
        section_p,
        text,
    }
}

#[derive(Clone, Copy, Debug)]
enum Edit {
    Set {
        target: Target,
        name: &'static str,
        value: &'static str,
    },
    Remove {
        target: Target,
        name: &'static str,
    },
    AppendChild {
        target: Target,
    },
    ChangeText,
}

const EDITS: &[Edit] = &[
    Edit::Set {
        target: Target::Inner,
        name: "class",
        value: "a b",
    },
    Edit::Set {
        target: Target::One,
        name: "class",
        value: "b",
    },
    Edit::Set {
        target: Target::Inner,
        name: "id",
        value: "renamed",
    },
    Edit::Set {
        target: Target::Two,
        name: "data-x",
        value: "1",
    },
    Edit::Remove {
        target: Target::One,
        name: "data-x",
    },
    Edit::Set {
        target: Target::TwoP,
        name: "class",
        value: "b",
    },
    Edit::Set {
        target: Target::SectionP,
        name: "class",
        value: "",
    },
    Edit::Set {
        target: Target::Span,
        name: "class",
        value: "a",
    },
    Edit::AppendChild {
        target: Target::One,
    },
    Edit::ChangeText,
];

const SELECTORS: &[&str] = &[
    "div { color: red; }",
    ".a .b { color: red; }",
    ".a > .b { color: red; }",
    ".a + .b { color: red; }",
    ".a ~ .b { color: red; }",
    "[data-x] .b { color: red; }",
    ":is(.a, #id) .b { color: red; }",
    ":not(.a) .b { color: red; }",
    "div:has(.a) .b { color: red; }",
    ".a:nth-child(2n) { color: red; }",
    ".b:hover { color: red; }",
    "div.a::before { content: \"x\"; }",
    "div.a::after { content: \"y\"; }",
];

fn old_attribute(fixture: &Fixture, node: NodeId, name: &str) -> Option<String> {
    fixture
        .doc
        .node(node)
        .as_element()
        .and_then(|element| element.get_attribute(name))
}

fn set_attr(doc: &mut Document, node: NodeId, name: &str, value: &str) {
    doc.node_mut(node)
        .as_element_mut()
        .expect("fixture target is an element")
        .set_attribute(Attribute::new(name, value), true);
}

fn remove_attr(doc: &mut Document, node: NodeId, name: &str) {
    doc.node_mut(node)
        .as_element_mut()
        .expect("fixture target is an element")
        .remove_attribute(name);
}

fn apply_edit(fixture: &mut Fixture, collection: &StyleCollection, edit: Edit) -> RestyleDamage {
    let mut damage = RestyleDamage::default();
    match edit {
        Edit::Set {
            target,
            name,
            value,
        } => {
            let node = fixture.node(target);
            let old = old_attribute(fixture, node, name);
            set_attr(&mut fixture.doc, node, name, value);
            damage.attribute_changed(collection, node, name, old.as_deref(), Some(value));
        }
        Edit::Remove { target, name } => {
            let node = fixture.node(target);
            let old = old_attribute(fixture, node, name);
            remove_attr(&mut fixture.doc, node, name);
            damage.attribute_changed(collection, node, name, old.as_deref(), None);
        }
        Edit::AppendChild { target } => {
            let parent = fixture.node(target);
            let child = fixture.doc.create_element(
                Namespace::Html,
                "p",
                vec![Attribute::new("class", "b")],
            );
            fixture.doc.append_child(parent, child);
            damage.children_changed(collection, parent);
        }
        Edit::ChangeText => {
            let text = fixture.text;
            let parent = fixture.section;
            fixture
                .doc
                .set_text_content(text, "world")
                .expect("text node has data");
            damage.character_data_changed(collection, parent);
        }
    }
    damage
}

fn check_case(css: &str, edit: Edit) {
    let mut fixture = fixture();
    let collection = collection_with(css);
    let (mut styles, mut pseudo_styles) = cold(&fixture.doc, &collection);
    let damage = apply_edit(&mut fixture, &collection, edit);
    let stats = restyle_document(
        &fixture.doc,
        &collection,
        &mut styles,
        &mut pseudo_styles,
        &damage,
    );
    let (cold_styles, cold_pseudo_styles) = cold(&fixture.doc, &collection);
    assert_eq!(
        styles, cold_styles,
        "element styles diverged: css={css:?} edit={edit:?} stats={stats:?}"
    );
    assert_eq!(
        pseudo_styles, cold_pseudo_styles,
        "pseudo styles diverged: css={css:?} edit={edit:?} stats={stats:?}"
    );
}

#[test]
fn incremental_restyle_matches_a_cold_pass() {
    for &css in SELECTORS {
        for &edit in EDITS {
            check_case(css, edit);
        }
    }
}

#[test]
fn deep_change_restyles_far_less_than_the_document() {
    let mut doc = Document::new();
    let html = doc.create_element(Namespace::Html, "html", vec![]);
    let body = doc.create_element(Namespace::Html, "body", vec![]);
    doc.append_child(doc.root(), html);
    doc.append_child(html, body);
    let mut deep = None;
    for row in 0..200 {
        let div = doc.create_element(
            Namespace::Html,
            "div",
            vec![Attribute::new("class", format!("row-{row}"))],
        );
        let p = doc.create_element(Namespace::Html, "p", vec![]);
        let span = doc.create_element(Namespace::Html, "span", vec![]);
        doc.append_child(body, div);
        doc.append_child(div, p);
        doc.append_child(p, span);
        deep = Some(span);
    }
    let deep = deep.expect("span");
    let collection = collection_with(".z { color: red; }");
    let (mut styles, mut pseudos) = cold(&doc, &collection);
    set_attr(&mut doc, deep, "class", "z");
    let mut damage = RestyleDamage::default();
    damage.attribute_changed(&collection, deep, "class", None, Some("z"));
    let stats = restyle_document(&doc, &collection, &mut styles, &mut pseudos, &damage);
    let elements = doc
        .descendants_inclusive(doc.root())
        .filter(|id| doc.node(*id).as_element().is_some())
        .count();
    eprintln!("pruning restyle stats: {stats:?} over {elements} elements");
    assert_eq!(stats.changed, 1);
    assert!(
        stats.restyled * 20 < elements,
        "restyled {} of {elements} elements",
        stats.restyled
    );
    let (cold_styles, _) = cold(&doc, &collection);
    assert_eq!(styles, cold_styles);
}

#[test]
fn sibling_combinators_restyle_later_siblings() {
    let mut doc = Document::new();
    let html = doc.create_element(Namespace::Html, "html", vec![]);
    let body = doc.create_element(Namespace::Html, "body", vec![]);
    let first = doc.create_element(Namespace::Html, "div", vec![]);
    let second = doc.create_element(Namespace::Html, "p", vec![Attribute::new("class", "b")]);
    let third = doc.create_element(Namespace::Html, "p", vec![Attribute::new("class", "b")]);
    doc.append_child(doc.root(), html);
    doc.append_child(html, body);
    doc.append_child(body, first);
    doc.append_child(body, second);
    doc.append_child(body, third);
    let collection = collection_with(".a + .b { color: red; } .a ~ .b { background-color: blue; }");
    let (mut styles, mut pseudos) = cold(&doc, &collection);
    set_attr(&mut doc, first, "class", "a");
    let mut damage = RestyleDamage::default();
    damage.attribute_changed(&collection, first, "class", None, Some("a"));
    let stats = restyle_document(&doc, &collection, &mut styles, &mut pseudos, &damage);
    let (cold_styles, _) = cold(&doc, &collection);
    assert_eq!(styles, cold_styles);
    assert!(stats.restyled >= 2, "both later siblings: {stats:?}");
}

#[test]
fn has_upward_flip_matches_cold() {
    let mut fixture = fixture();
    let collection = collection_with("div:has(.a) .b { color: red; }");
    let (mut styles, mut pseudos) = cold(&fixture.doc, &collection);
    let inner = fixture.inner;
    set_attr(&mut fixture.doc, inner, "class", "a b");
    let mut damage = RestyleDamage::default();
    damage.attribute_changed(&collection, inner, "class", Some("b"), Some("a b"));
    let stats = restyle_document(
        &fixture.doc,
        &collection,
        &mut styles,
        &mut pseudos,
        &damage,
    );
    let (cold_styles, _) = cold(&fixture.doc, &collection);
    assert_eq!(styles, cold_styles);
    // The span is a *sibling* of the changed element: only the anchor's `:has()` flip
    // can reach it.
    assert_ne!(
        cold_styles[&fixture.span].color, cold_styles[&fixture.section_p].color,
        "the fixture must exercise the anchor flip"
    );
    assert_eq!(
        styles[&fixture.span].color,
        cold_styles[&fixture.span].color
    );
    eprintln!(":has restyle stats: {stats:?}");
}

#[test]
fn has_subject_anchor_probe_narrows_the_restyle() {
    let mut fixture = fixture();
    let collection = collection_with("div:has(.a) { color: red; }");
    let (mut styles, mut pseudos) = cold(&fixture.doc, &collection);
    let inner = fixture.inner;
    set_attr(&mut fixture.doc, inner, "class", "a b");
    let mut damage = RestyleDamage::default();
    damage.attribute_changed(&collection, inner, "class", Some("b"), Some("a b"));
    let stats = restyle_document(
        &fixture.doc,
        &collection,
        &mut styles,
        &mut pseudos,
        &damage,
    );
    let elements = fixture
        .doc
        .descendants_inclusive(fixture.doc.root())
        .filter(|id| fixture.doc.node(*id).as_element().is_some())
        .count();
    eprintln!(":has probe stats: {stats:?} over {elements} elements");
    let (cold_styles, _) = cold(&fixture.doc, &collection);
    assert_eq!(styles, cold_styles);
    assert!(
        stats.restyled < elements,
        "probe must narrow: {stats:?} over {elements} elements"
    );
}

#[test]
fn pseudo_element_entries_are_removed_when_the_rule_stops_matching() {
    let mut fixture = fixture();
    let collection = collection_with("div.a::before { content: \"x\"; }");
    let (mut styles, mut pseudos) = cold(&fixture.doc, &collection);
    assert!(pseudos.contains_key(&(fixture.one, PseudoElement::Before)));
    let one = fixture.one;
    set_attr(&mut fixture.doc, one, "class", "b");
    let mut damage = RestyleDamage::default();
    damage.attribute_changed(&collection, one, "class", Some("a"), Some("b"));
    restyle_document(
        &fixture.doc,
        &collection,
        &mut styles,
        &mut pseudos,
        &damage,
    );
    assert!(!pseudos.contains_key(&(one, PseudoElement::Before)));
    let (cold_styles, cold_pseudos) = cold(&fixture.doc, &collection);
    assert_eq!(styles, cold_styles);
    assert_eq!(pseudos, cold_pseudos);
}

#[test]
fn stale_rule_index_falls_back_to_a_full_pass() {
    let mut fixture = fixture();
    let mut collection = collection_with("[data-x] { color: red; }");
    let (mut styles, mut pseudos) = cold(&fixture.doc, &collection);
    // Direct mutation of the public rules vector makes the index stale.
    let extra = collection.rules[0].clone();
    collection.rules.push(extra);
    assert!(collection.invalidation_map().is_none());
    let two = fixture.two;
    set_attr(&mut fixture.doc, two, "data-x", "1");
    let mut damage = RestyleDamage::default();
    damage.attribute_changed(&collection, two, "data-x", None, Some("1"));
    let stats = restyle_document(
        &fixture.doc,
        &collection,
        &mut styles,
        &mut pseudos,
        &damage,
    );
    assert_eq!(stats.dirty_roots, 1, "conservative fallback: {stats:?}");
    let (cold_styles, cold_pseudos) = cold(&fixture.doc, &collection);
    assert_eq!(styles, cold_styles);
    assert_eq!(pseudos, cold_pseudos);
}

#[test]
fn damage_for_a_removed_node_does_not_panic() {
    let mut fixture = fixture();
    let collection = collection_with(".a { color: red; } .b { color: blue; }");
    let (mut styles, mut pseudos) = cold(&fixture.doc, &collection);
    let (one, inner) = (fixture.one, fixture.inner);
    fixture
        .doc
        .remove_child(one, inner)
        .expect("inner is a child");
    let mut damage = RestyleDamage::default();
    damage.removed(inner);
    damage.attribute_changed(&collection, inner, "class", Some("b"), Some("a"));
    damage.subtree(inner);
    restyle_document(
        &fixture.doc,
        &collection,
        &mut styles,
        &mut pseudos,
        &damage,
    );
    let (cold_styles, cold_pseudos) = cold(&fixture.doc, &collection);
    assert_eq!(styles, cold_styles);
    assert_eq!(pseudos, cold_pseudos);
}

#[test]
fn element_replacement_matches_a_cold_pass() {
    let mut doc = Document::new();
    let html = doc.create_element(Namespace::Html, "html", vec![]);
    let body = doc.create_element(Namespace::Html, "body", vec![]);
    let old = doc.create_element(
        Namespace::Html,
        "span",
        vec![
            Attribute::new("data-role", "icon"),
            Attribute::new("class", "icon"),
        ],
    );
    let sibling = doc.create_element(Namespace::Html, "p", vec![Attribute::new("class", "sib")]);
    doc.append_child(doc.root(), html);
    doc.append_child(html, body);
    doc.append_child(body, old);
    doc.append_child(body, sibling);

    // Tag, sibling-combinator and attribute-dependent effects all change when the
    // span becomes an img without the data-role attribute.
    let collection = collection_with(
        "span { color: rgb(255, 0, 0); } img { color: rgb(0, 0, 255); } \
         span + p { margin-left: 10px; } img + p { margin-left: 20px; } \
         [data-role] + p { padding-left: 5px; }",
    );
    let (mut styles, mut pseudos) = cold(&doc, &collection);

    let image = doc.create_element(
        Namespace::Html,
        "img",
        vec![Attribute::new("src", "data:image/svg+xml;base64,AA==")],
    );
    doc.insert_before(old, image);
    doc.remove_subtree(old);
    let mut damage = RestyleDamage::default();
    damage.element_replaced(
        &collection,
        image,
        "span",
        "img",
        &["data-role".to_owned(), "class".to_owned(), "src".to_owned()],
    );
    let stats = restyle_document(&doc, &collection, &mut styles, &mut pseudos, &damage);
    assert!(
        stats.dirty_roots >= 1,
        "the replacement must mark the new element and affected siblings: {stats:?}"
    );
    // The replaced span's subtree entries are detached and must not leak into the
    // comparison (the pipeline purges them before finalize).
    styles.retain(|node, _| doc.try_node(*node).is_some());
    pseudos.retain(|(node, _), _| doc.try_node(*node).is_some());

    let (cold_styles, cold_pseudos) = cold(&doc, &collection);
    assert_eq!(
        styles, cold_styles,
        "incremental replacement must match a cold pass"
    );
    assert_eq!(pseudos, cold_pseudos);
}
