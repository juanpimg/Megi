//! WHATWG HTML §4.13.5: the document-level record of *defined* custom elements.
//!
//! A custom element is defined once its definition exists in the
//! `CustomElementRegistry`; `:defined` (Selectors Level 4 §5.4) has to answer that
//! question from the style engine, which never sees the JS realm. The document
//! therefore carries the set of registered names, and the realm mirrors every
//! successful `customElements.define()` into it.

use megi_core::Document;

#[test]
fn a_fresh_document_defines_no_custom_elements() {
    let document = Document::new();
    assert!(!document.is_custom_element_defined("my-widget"));
}

#[test]
fn a_defined_custom_element_is_recorded_by_local_name() {
    let mut document = Document::new();
    document.define_custom_element("my-widget");
    assert!(document.is_custom_element_defined("my-widget"));
    assert!(
        !document.is_custom_element_defined("my-other-widget"),
        "only the registered name may be reported as defined"
    );
}

#[test]
fn defining_the_same_custom_element_twice_is_idempotent() {
    let mut document = Document::new();
    document.define_custom_element("my-widget");
    document.define_custom_element("my-widget");
    assert!(document.is_custom_element_defined("my-widget"));
}

#[test]
fn defined_custom_elements_survive_a_document_clone() {
    let mut document = Document::new();
    document.define_custom_element("my-widget");
    let clone = document.clone();
    assert!(
        clone.is_custom_element_defined("my-widget"),
        "the realm hands the document back by value; the record must travel with it"
    );
}

#[test]
fn defined_names_are_enumerable_in_sorted_order() {
    // Style caches hash the document's style inputs and need the definitions as data.
    let mut document = Document::new();
    document.define_custom_element("z-widget");
    document.define_custom_element("a-widget");
    let names: Vec<&str> = document.defined_custom_element_names().collect();
    assert_eq!(names, ["a-widget", "z-widget"]);
}
