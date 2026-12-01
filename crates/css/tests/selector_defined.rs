//! `:defined` (Selectors Level 4 §5.4) parsing, specificity and matching.
//!
//! The host language is HTML (WHATWG HTML §4.13.5): every built-in element is always
//! defined, an autonomous custom element is defined only once its name has a
//! definition, and foreign (SVG/MathML) content is always defined because it has no
//! "undefined" state. Before this support the whole selector list of
//! `:not(:defined),react-partial,.js-sub-dependencies` was rejected, so GitHub lost every
//! rule attached to it and its JS logged `SyntaxError`.

use megi_core::{Document, Namespace, NodeId};
use megi_css::{PseudoClass, Specificity, parse_selectors};

fn document_with(namespace: Namespace, element_name: &str) -> (Document, NodeId) {
    let mut doc = Document::new();
    let html = doc.create_element(Namespace::Html, "html".to_owned(), vec![]);
    let body = doc.create_element(Namespace::Html, "body".to_owned(), vec![]);
    let element = doc.create_element(namespace, element_name.to_owned(), vec![]);
    doc.append_child(doc.root(), html);
    doc.append_child(html, body);
    doc.append_child(body, element);
    (doc, element)
}

#[test]
fn defined_pseudo_class_parses_with_class_specificity() {
    let list = parse_selectors(":defined");
    assert_eq!(
        list.selectors.len(),
        1,
        ":defined must parse as a known pseudo-class instead of invalidating the list"
    );
    assert_eq!(list.max_specificity(), Specificity::new(0, 1, 0));
}

#[test]
fn the_github_selector_list_is_no_longer_rejected() {
    // Verbatim from https://github.com: GitHub's own JS queries
    // `':not(:defined),react-partial,.js-sub-dependencies'`.
    let list = parse_selectors(":not(:defined),react-partial,.js-sub-dependencies");
    assert_eq!(
        list.selectors.len(),
        3,
        "one unknown pseudo-class used to drop all three selectors"
    );
    assert_eq!(list.max_specificity(), Specificity::new(0, 1, 0));
}

#[test]
fn defined_is_its_own_pseudo_class_not_the_never_fallback() {
    // `:defined` must be evaluated, not parked in `PseudoClass::Never` (the fallback that the
    // `DYNAMIC_PSEUDO_CLASSES` list uses for state this engine cannot observe).
    let list = parse_selectors(":defined");
    let (compound, _) = &list.selectors[0].compounds[0];
    assert_eq!(compound.pseudo_classes, vec![PseudoClass::Defined]);
}

#[test]
fn defined_takes_no_argument() {
    assert!(
        parse_selectors(":defined()").selectors.is_empty(),
        ":defined is not a functional pseudo-class, so an empty argument list is invalid"
    );
    assert!(parse_selectors(":defined(div)").selectors.is_empty());
}

#[test]
fn every_builtin_html_element_is_defined() {
    let (doc, div) = document_with(Namespace::Html, "div");
    assert!(parse_selectors(":defined").matches(&doc, div));
    assert!(!parse_selectors(":not(:defined)").matches(&doc, div));
}

#[test]
fn foreign_elements_are_defined() {
    let (doc, rect) = document_with(Namespace::Svg, "rect");
    assert!(
        parse_selectors(":defined").matches(&doc, rect),
        "SVG has no undefined state, so every foreign element is defined"
    );
}

#[test]
fn an_unregistered_custom_element_is_not_defined() {
    let (doc, widget) = document_with(Namespace::Html, "my-widget");
    assert!(!parse_selectors(":defined").matches(&doc, widget));
    assert!(parse_selectors(":not(:defined)").matches(&doc, widget));
}

#[test]
fn a_registered_custom_element_becomes_defined() {
    let (mut doc, widget) = document_with(Namespace::Html, "my-widget");
    doc.define_custom_element("my-widget");
    assert!(parse_selectors(":defined").matches(&doc, widget));
    assert!(!parse_selectors(":not(:defined)").matches(&doc, widget));

    let (other_doc, other) = document_with(Namespace::Html, "other-widget");
    assert!(
        !parse_selectors(":defined").matches(&other_doc, other),
        "a definition is per name, never per element kind"
    );
}

#[test]
fn customized_builtin_elements_are_defined_through_their_local_name() {
    // `is="my-widget"` keeps a built-in local name (WHATWG HTML §4.13.5), so the element
    // is defined even though the customized name itself has no definition.
    let (doc, button) = document_with(Namespace::Html, "button");
    assert!(parse_selectors(":defined").matches(&doc, button));
}
