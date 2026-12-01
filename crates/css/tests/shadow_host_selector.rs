//! `:host` support for declarative shadow roots (CSS Scoping Level 1 §3).
//!
//! The renderer marks an expanded shadow host with a reserved attribute
//! (`megi_css::SHADOW_HOST_ATTRIBUTE`) because this engine flattens the shadow tree into
//! the host instead of keeping a separate scope. `:host` therefore matches exactly the
//! elements carrying that marker, and `:host(<compound>)` additionally requires the
//! argument to match the host itself.

use megi_core::{Attribute, Document, Namespace, NodeId};
use megi_css::{Specificity, parse_selectors};

fn shadow_host_marker() -> Attribute {
    Attribute::new("data-megi-shadow-host".to_owned(), "open".to_owned())
}

fn document_with(element_name: &str, attributes: Vec<Attribute>) -> (Document, NodeId) {
    let mut doc = Document::new();
    let html = doc.create_element(Namespace::Html, "html".to_owned(), vec![]);
    let body = doc.create_element(Namespace::Html, "body".to_owned(), vec![]);
    let element = doc.create_element(Namespace::Html, element_name.to_owned(), attributes);
    doc.append_child(doc.root(), html);
    doc.append_child(html, body);
    doc.append_child(body, element);
    (doc, element)
}

#[test]
fn host_pseudo_class_parses_with_pseudo_class_specificity() {
    let host = parse_selectors(":host");
    assert_eq!(
        host.selectors.len(),
        1,
        ":host must parse as a pseudo-class instead of invalidating the selector list"
    );
    assert_eq!(host.max_specificity(), Specificity::new(0, 1, 0));
}

#[test]
fn host_matches_only_marked_shadow_hosts() {
    let (doc, host) = document_with("my-widget", vec![shadow_host_marker()]);
    let (plain_doc, plain) = document_with("my-widget", vec![]);
    let selector = parse_selectors(":host");
    assert!(
        selector.matches(&doc, host),
        ":host must match a shadow host"
    );
    assert!(
        !selector.matches(&plain_doc, plain),
        ":host must not match an ordinary element"
    );
}

#[test]
fn host_functional_argument_filters_the_host() {
    let (doc, host) = document_with(
        "my-widget",
        vec![
            shadow_host_marker(),
            Attribute::new("class".to_owned(), "card wide".to_owned()),
        ],
    );
    let (plain_doc, plain) = document_with("my-widget", vec![shadow_host_marker()]);
    let matching = parse_selectors(":host(.card)");
    assert!(matching.matches(&doc, host));
    assert!(!matching.matches(&plain_doc, plain));
    // A plain compound argument is fine; `:host` itself needs no argument.
    assert!(parse_selectors(":host(my-widget)").matches(&doc, host));
    assert!(!parse_selectors(":host(span)").matches(&doc, host));
}

#[test]
fn host_specificity_includes_the_argument() {
    assert_eq!(
        parse_selectors(":host(.card)").max_specificity(),
        Specificity::new(0, 2, 0)
    );
    assert_eq!(
        parse_selectors(":host(#id)").max_specificity(),
        Specificity::new(1, 1, 0)
    );
}

#[test]
fn host_rejects_complex_arguments() {
    // CSS Scoping Level 1 §3: `:host()` takes a <compound-selector>, so a complex
    // selector invalidates the list instead of over-matching.
    assert!(
        parse_selectors(":host(div span)").selectors.is_empty(),
        "a descendant combinator is not a valid :host() argument"
    );
}
