use megi_core::{Attribute, Document, Namespace, NodeId};
use megi_css::Color;

fn append(doc: &mut Document, parent: NodeId, name: &str, attrs: &[(&str, &str)]) -> NodeId {
    let attributes = attrs
        .iter()
        .map(|(key, value)| Attribute::new(*key, *value))
        .collect();
    let node = doc.create_element(Namespace::Html, name, attributes);
    doc.append_child(parent, node);
    node
}

/// WHATWG HTML §15.3.2: `<font size>` maps to the legacy absolute size keywords.
/// Chromium renders `1`…`7` as `x-small`, `small`, `medium`, `large`, `x-large`,
/// `xx-large` and `xxx-large`; a signed value is relative to the default `3` and is
/// clamped to `1…7`, and anything invalid leaves the initial font size alone.
#[test]
fn presentational_font_size_maps_to_absolute_keywords() {
    let mut doc = Document::new();
    let root = doc.root();
    let html = append(&mut doc, root, "html", &[]);
    let body = append(&mut doc, html, "body", &[]);
    let sizes: Vec<NodeId> = (1..=7)
        .map(|size| append(&mut doc, body, "font", &[("size", &size.to_string())]))
        .collect();
    let relative_up = append(&mut doc, body, "font", &[("size", "+2")]);
    let relative_down = append(&mut doc, body, "font", &[("size", "-1")]);
    let clamped_low = append(&mut doc, body, "font", &[("size", "-9")]);
    let clamped_high = append(&mut doc, body, "font", &[("size", "9")]);
    let zero = append(&mut doc, body, "font", &[("size", "0")]);
    let invalid = append(&mut doc, body, "font", &[("size", "huge")]);
    let nested = append(&mut doc, body, "div", &[("style", "font-size: 20px")]);
    let nested_relative = append(&mut doc, nested, "font", &[("size", "+1")]);

    let styles = megi_css::resolve_document_styles(&doc, Some(""));
    let font_sizes: Vec<f32> = sizes.iter().map(|id| styles[id].font_size).collect();
    assert_eq!(font_sizes, vec![10.0, 13.0, 16.0, 18.0, 24.0, 32.0, 48.0]);
    assert_eq!(styles[&relative_up].font_size, 24.0);
    assert_eq!(styles[&relative_down].font_size, 13.0);
    assert_eq!(styles[&clamped_low].font_size, 10.0);
    assert_eq!(styles[&clamped_high].font_size, 48.0);
    assert_eq!(styles[&zero].font_size, 10.0);
    assert_eq!(styles[&invalid].font_size, 16.0);
    // A relative size resolves against the default 3, not against the parent's size.
    assert_eq!(styles[&nested_relative].font_size, 18.0);
}

/// WHATWG HTML §15.3.2: `<font color>` maps to `color` and `<font face>` to a
/// comma-separated `font-family` list.
#[test]
fn presentational_font_colour_and_face_map_to_css() {
    let mut doc = Document::new();
    let root = doc.root();
    let html = append(&mut doc, root, "html", &[]);
    let body = append(&mut doc, html, "body", &[]);
    let green = append(&mut doc, body, "font", &[("color", "#008000")]);
    let named = append(&mut doc, body, "font", &[("color", "red")]);
    let invalid = append(&mut doc, body, "font", &[("color", "not-a-colour")]);
    let face = append(&mut doc, body, "font", &[("face", "Arial, Helvetica")]);
    let hostile = append(&mut doc, body, "font", &[("face", "x; color: red")]);

    let styles = megi_css::resolve_document_styles(&doc, Some(""));
    assert_eq!(styles[&green].color, Color::new(0, 128, 0, 255));
    assert_eq!(styles[&named].color, Color::new(255, 0, 0, 255));
    assert_eq!(styles[&invalid].color, Color::BLACK);
    assert_eq!(styles[&face].font_family, "Arial, Helvetica");
    assert_eq!(styles[&hostile].font_family, "Times New Roman");
}

/// Presentational hints sit below author rules: author CSS and inline styles still win.
#[test]
fn author_css_outranks_the_font_hint() {
    let mut doc = Document::new();
    let root = doc.root();
    let html = append(&mut doc, root, "html", &[]);
    let body = append(&mut doc, html, "body", &[]);
    let authored = append(
        &mut doc,
        body,
        "font",
        &[("size", "7"), ("color", "red"), ("class", "authored")],
    );
    let inline = append(
        &mut doc,
        body,
        "font",
        &[("size", "7"), ("style", "font-size: 21px")],
    );

    let styles = megi_css::resolve_document_styles(
        &doc,
        Some(".authored { font-size: 20px; color: blue; }"),
    );
    assert_eq!(styles[&authored].font_size, 20.0);
    assert_eq!(styles[&authored].color, Color::new(0, 0, 255, 255));
    assert_eq!(styles[&inline].font_size, 21.0);
}
