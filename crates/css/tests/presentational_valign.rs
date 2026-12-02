use megi_core::{Attribute, Document, Namespace, NodeId};
use megi_css::{Length, VerticalAlign};

fn append(doc: &mut Document, parent: NodeId, name: &str, attrs: &[(&str, &str)]) -> NodeId {
    let attributes = attrs
        .iter()
        .map(|(key, value)| Attribute::new(*key, *value))
        .collect();
    let node = doc.create_element(Namespace::Html, name, attributes);
    doc.append_child(parent, node);
    node
}

/// WHATWG HTML §15.3.3: the legacy `valign` attribute on a table cell is a
/// presentational hint mapped to `vertical-align`. The mapping is ASCII case-insensitive,
/// only `baseline`/`top`/`middle`/`bottom` are keywords (an invalid value produces no
/// declaration, so the UA default applies) and author CSS wins over the hint.
#[test]
fn presentational_valign_on_cell_maps_to_vertical_align() {
    let mut doc = Document::new();
    let root = doc.root();
    let html = append(&mut doc, root, "html", &[]);
    let body = append(&mut doc, html, "body", &[]);
    let table = append(&mut doc, body, "table", &[]);
    let row = append(&mut doc, table, "tr", &[]);
    let top = append(&mut doc, row, "td", &[("valign", "top")]);
    let upper = append(&mut doc, row, "td", &[("valign", "MIDDLE")]);
    let bottom = append(&mut doc, row, "th", &[("valign", "bottom")]);
    let baseline = append(&mut doc, row, "td", &[("valign", "baseline")]);
    let invalid = append(&mut doc, row, "td", &[("valign", "foo")]);
    let authored = append(
        &mut doc,
        row,
        "td",
        &[("valign", "top"), ("class", "authored")],
    );

    let styles =
        megi_css::resolve_document_styles(&doc, Some(".authored { vertical-align: bottom; }"));
    assert_eq!(styles[&top].vertical_align, VerticalAlign::Top);
    assert_eq!(styles[&upper].vertical_align, VerticalAlign::Middle);
    assert_eq!(styles[&bottom].vertical_align, VerticalAlign::Bottom);
    assert_eq!(styles[&baseline].vertical_align, VerticalAlign::Baseline);
    assert_eq!(styles[&invalid].vertical_align, VerticalAlign::Baseline);
    assert_eq!(styles[&authored].vertical_align, VerticalAlign::Bottom);
}

/// WHATWG HTML §15.3.1: the legacy `link` attribute on `<body>` is a
/// presentational hint mapped to `color` on the links it contains.
#[test]
fn presentational_body_link_maps_to_link_color() {
    let mut doc = Document::new();
    let root = doc.root();
    let html = append(&mut doc, root, "html", &[]);
    let body = append(&mut doc, html, "body", &[("link", "#ff0000")]);
    let link = append(&mut doc, body, "a", &[]);

    let styles = megi_css::resolve_document_styles(&doc, Some(""));
    assert_eq!(
        styles[&link].color,
        megi_css::Color::new(0xFF, 0x00, 0x00, 0xFF)
    );
}

/// WHATWG HTML §15.3.1: `vlink` applies to visited links.
#[test]
fn presentational_body_vlink_maps_to_visited_link_color() {
    let mut doc = Document::new();
    let root = doc.root();
    let html = append(&mut doc, root, "html", &[]);
    let body = append(&mut doc, html, "body", &[("vlink", "#00ff00")]);
    let link = append(
        &mut doc,
        body,
        "a",
        &[
            ("href", "https://example.test/x"),
            ("data-megi-visited", ""),
        ],
    );

    let styles = megi_css::resolve_document_styles(&doc, Some(""));
    assert_eq!(
        styles[&link].color,
        megi_css::Color::new(0x00, 0xFF, 0x00, 0xFF)
    );
}

/// WHATWG HTML §15.3.1: `alink` applies to active links.
#[test]
fn presentational_body_alink_maps_to_active_link_color() {
    let mut doc = Document::new();
    let root = doc.root();
    let html = append(&mut doc, root, "html", &[]);
    let body = append(&mut doc, html, "body", &[("alink", "#0000ff")]);
    let link = append(&mut doc, body, "a", &[("data-megi-active", "")]);

    let styles = megi_css::resolve_document_styles(&doc, Some(""));
    assert_eq!(
        styles[&link].color,
        megi_css::Color::new(0x00, 0x00, 0xFF, 0xFF)
    );
}

/// WHATWG HTML §15.3.2: `align` on `<img>` maps to `float`/`vertical-align`.
#[test]
fn presentational_img_align_maps_to_float_and_vertical_align() {
    let mut doc = Document::new();
    let root = doc.root();
    let html = append(&mut doc, root, "html", &[]);
    let body = append(&mut doc, html, "body", &[]);
    let left = append(&mut doc, body, "img", &[("align", "left")]);
    let right = append(&mut doc, body, "img", &[("align", "RIGHT")]);
    let middle = append(&mut doc, body, "img", &[("align", "middle")]);

    let styles = megi_css::resolve_document_styles(&doc, Some(""));
    assert_eq!(styles[&left].float, megi_css::Float::Left);
    assert_eq!(styles[&right].float, megi_css::Float::Right);
    assert_eq!(
        styles[&middle].vertical_align,
        megi_css::VerticalAlign::Middle
    );
}

/// WHATWG HTML §15.3.4: legacy `bordercolor` on table parts maps to `border-color`.
#[test]
fn presentational_bordercolor_on_table_maps_to_border_color() {
    let mut doc = Document::new();
    let root = doc.root();
    let html = append(&mut doc, root, "html", &[]);
    let body = append(&mut doc, html, "body", &[]);
    let table = append(&mut doc, body, "table", &[("bordercolor", "#123456")]);

    let styles = megi_css::resolve_document_styles(&doc, Some(""));
    assert_eq!(
        styles[&table].border_color.top,
        megi_css::Color::new(0x12, 0x34, 0x56, 0xFF)
    );
}

/// WHATWG HTML §15.2: `hspace`/`vspace` on `<img>` map to margins.
#[test]
fn presentational_img_hspace_vspace_map_to_margins() {
    let mut doc = Document::new();
    let root = doc.root();
    let html = append(&mut doc, root, "html", &[]);
    let body = append(&mut doc, html, "body", &[]);
    let img = append(&mut doc, body, "img", &[("hspace", "5"), ("vspace", "3")]);

    let styles = megi_css::resolve_document_styles(&doc, Some(""));
    assert_eq!(styles[&img].margin.left, Length::Px(5.0));
    assert_eq!(styles[&img].margin.right, Length::Px(5.0));
    assert_eq!(styles[&img].margin.top, Length::Px(3.0));
    assert_eq!(styles[&img].margin.bottom, Length::Px(3.0));
}

/// WHATWG HTML §15.2.6: `border` on `<img>` maps to `border-width`.
#[test]
fn presentational_img_border_maps_to_border_width() {
    let mut doc = Document::new();
    let root = doc.root();
    let html = append(&mut doc, root, "html", &[]);
    let body = append(&mut doc, html, "body", &[]);
    let img = append(&mut doc, body, "img", &[("border", "3")]);

    let styles = megi_css::resolve_document_styles(&doc, Some(""));
    assert_eq!(styles[&img].border_width.top, 3.0);
    assert_eq!(styles[&img].border_width.left, 3.0);
}

/// WHATWG HTML §15.3.8: legacy `border` on `<table>` maps to `border-width`.
#[test]
fn presentational_table_border_maps_to_border_width() {
    let mut doc = Document::new();
    let root = doc.root();
    let html = append(&mut doc, root, "html", &[]);
    let body = append(&mut doc, html, "body", &[]);
    let table = append(&mut doc, body, "table", &[("border", "3")]);

    let styles = megi_css::resolve_document_styles(&doc, Some(""));
    assert_eq!(styles[&table].border_width.top, 3.0);
    assert_eq!(styles[&table].border_width.left, 3.0);
}

/// WHATWG HTML §15.2: `hspace`/`vspace` also apply to legacy replaced elements.
#[test]
fn presentational_applet_hspace_vspace_map_to_margins() {
    let mut doc = Document::new();
    let root = doc.root();
    let html = append(&mut doc, root, "html", &[]);
    let body = append(&mut doc, html, "body", &[]);
    let applet = append(
        &mut doc,
        body,
        "applet",
        &[("hspace", "5"), ("vspace", "3")],
    );

    let styles = megi_css::resolve_document_styles(&doc, Some(""));
    assert_eq!(styles[&applet].margin.left, megi_css::Length::Px(5.0));
    assert_eq!(styles[&applet].margin.top, megi_css::Length::Px(3.0));
}
