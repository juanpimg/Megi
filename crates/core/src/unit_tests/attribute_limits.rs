//! Attribute count/value caps (anti-DoS bounds) and the large `data:` URL allowance.

use crate::*;

#[test]
fn set_attribute_overwrite_respects_value_byte_cap() {
    // Regression test for #1106: the overwrite path used by scripted setters
    // bypassed MAX_ATTRIBUTE_VALUE_BYTES.
    let mut element = ElementData::new(Namespace::Html, "div");
    assert!(element.set_attribute(Attribute::new("id", "x"), false));
    assert!(
        !element.set_attribute(
            Attribute::new("id", "y".repeat(MAX_ATTRIBUTE_VALUE_BYTES + 1)),
            true
        ),
        "an oversized overwrite must be rejected"
    );
    assert_eq!(element.get_attribute("id"), Some("x"));
    // A value within the cap still overwrites normally.
    let allowed = "y".repeat(MAX_ATTRIBUTE_VALUE_BYTES);
    assert!(!element.set_attribute(Attribute::new("id", allowed.clone()), true));
    assert_eq!(element.get_attribute("id"), Some(allowed.as_str()));
}

#[test]
fn create_element_enforces_attribute_limits() {
    // #1733: embedders must not bypass the caps enforced by `set_attribute`.
    let mut doc = Document::new();
    let oversized: Vec<Attribute> = (0..MAX_ATTRIBUTES_PER_ELEMENT + 10)
        .map(|_| Attribute::new("a", "x"))
        .collect();
    let element = doc.create_element(Namespace::Html, "div", oversized);
    let attrs = &doc.node(element).as_element().unwrap().attributes;
    assert_eq!(attrs.len(), MAX_ATTRIBUTES_PER_ELEMENT);

    let values = vec![Attribute::new(
        "long",
        "é".repeat(MAX_ATTRIBUTE_VALUE_BYTES),
    )];
    let element = doc.create_element(Namespace::Html, "span", values);
    let value = &doc.node(element).as_element().unwrap().attributes[0].value;
    assert!(value.len() <= MAX_ATTRIBUTE_VALUE_BYTES);
    assert!(value.is_char_boundary(value.len()));
}

#[test]
fn large_data_url_attribute_values_are_kept() {
    // A 64 KiB cap silently truncated the base64 data: URL of an inline SVG (sqlite.org
    // pikchr diagrams are ~50 KiB of markup, ~67 KiB once base64-encoded).
    let mut doc = Document::new();
    let payload = "A".repeat(128 * 1024);
    let element = doc.create_element(
        Namespace::Html,
        "img",
        vec![Attribute::new(
            "src",
            format!("data:image/svg+xml;base64,{payload}"),
        )],
    );
    let value = &doc.node(element).as_element().unwrap().attributes[0].value;
    assert_eq!(
        value.len(),
        "data:image/svg+xml;base64,".len() + payload.len()
    );
    assert!(value.ends_with(&payload));
}
