//! #1360: direct tests for the cascade core that were previously exercised only indirectly
//! through layout/render: numeric specificity, Selectors-4 pseudo-classes, and the
//! `animation-*`/`transition-*` longhands.

use std::collections::HashMap;

use megi_core::{Attribute, Document, Namespace, NodeId};
use megi_css::selector::{Specificity, parse_selectors};
use megi_css::{Color, ComputedStyle, Display, Length, Origin, StyleCollection, TextAlign};

fn append(doc: &mut Document, parent: NodeId, name: &str, attrs: &[(&str, &str)]) -> NodeId {
    let attributes = attrs
        .iter()
        .map(|(key, value)| Attribute::new(*key, *value))
        .collect();
    let node = doc.create_element(Namespace::Html, name, attributes);
    doc.append_child(parent, node);
    node
}

fn page() -> (Document, NodeId, HashMap<NodeId, ComputedStyle>) {
    let mut doc = Document::new();
    let root = doc.root();
    let html = append(&mut doc, root, "html", &[]);
    let body = append(&mut doc, html, "body", &[]);
    let target = append(&mut doc, body, "div", &[("class", "x"), ("id", "t")]);
    let styles = megi_css::resolve_document_styles(&doc, Some(""));
    (doc, target, styles)
}

fn specificity(selector: &str) -> Specificity {
    parse_selectors(selector)
        .selectors
        .first()
        .expect("selector")
        .specificity()
}

#[test]
fn numeric_specificity_orders_id_class_type() {
    assert!(specificity("#t") > specificity(".x"));
    assert!(specificity(".x") > specificity("div"));
    assert!(specificity("div.x") > specificity(".x"));
    assert_eq!(specificity("#t.x"), Specificity::new(1, 1, 0));
}

#[test]
fn is_not_has_use_most_specific_argument_where_is_zero() {
    assert_eq!(specificity(":is(#t, .x)"), Specificity::new(1, 0, 0));
    assert_eq!(specificity(":where(#t, .x)"), Specificity::new(0, 0, 0));
    assert_eq!(specificity(":not(.x)"), Specificity::new(0, 1, 0));
    assert_eq!(specificity(":has(> div)"), Specificity::new(0, 0, 1));
}

#[test]
fn cascade_prefers_higher_specificity_regardless_of_order() {
    let mut doc = Document::new();
    let root = doc.root();
    let html = append(&mut doc, root, "html", &[]);
    let body = append(&mut doc, html, "body", &[]);
    let target = append(&mut doc, body, "div", &[("class", "x"), ("id", "t")]);
    let styles = megi_css::resolve_document_styles_with_viewport(
        &doc,
        Some("div { width: 5px; } #t { width: 10px; } .x { width: 7px; }"),
        800.0,
        600.0,
    );
    assert_eq!(styles.get(&target).expect("style").width, Length::Px(10.0));
}

#[test]
fn pseudo_class_selectors_match_the_target() {
    let (doc, target, _) = page();
    for selector in [":is(.x)", ":not(.y)", "div.x", "#t"] {
        assert!(
            parse_selectors(selector).matches(&doc, target),
            "{selector} must match"
        );
    }
}

#[test]
fn animation_and_transition_longhands_are_computed() {
    let mut doc = Document::new();
    let root = doc.root();
    let html = append(&mut doc, root, "html", &[]);
    let body = append(&mut doc, html, "body", &[]);
    let target = append(&mut doc, body, "div", &[("class", "x")]);
    let styles = megi_css::resolve_document_styles_with_viewport(
        &doc,
        Some(
            ".x { animation-name: fade; animation-duration: 250ms; \
                 transition-property: opacity; transition-duration: 100ms; }",
        ),
        800.0,
        600.0,
    );
    let style = styles.get(&target).expect("style");
    assert_eq!(style.animations.first().expect("animation").name, "fade");
    assert_eq!(
        style.animations.first().expect("animation").duration_ms,
        250.0
    );
    assert!(!style.transitions.is_empty());
}

#[test]
fn style_collection_records_rules_for_each_group() {
    let mut collection = StyleCollection::new();
    collection.add_css("div { width: 1px; } span { width: 2px; }", Origin::Author);
    assert_eq!(collection.rules.len(), 2);
    assert_eq!(collection.rules[0].declarations.len(), 1);
    assert_eq!(collection.rules[0].declarations[0].name, "width");
    assert_eq!(collection.rules[0].declarations[0].raw_value, "1px");
    assert_eq!(collection.rules[1].declarations.len(), 1);
    assert_eq!(collection.rules[1].declarations[0].name, "width");
    assert_eq!(collection.rules[1].declarations[0].raw_value, "2px");

    // Parsing a stylesheet is independent from recording rules into a collection.
    let stylesheet = megi_css::parse_stylesheet("div { color: red; }");
    assert_eq!(stylesheet.rules.len(), 1);
}

#[test]
fn lang_pseudo_class_matches_inherited_language_and_prefix_ranges() {
    let mut doc = Document::new();
    let root = doc.root();
    let html = append(&mut doc, root, "html", &[("lang", "en-GB")]);
    let body = append(&mut doc, html, "body", &[]);
    let target = append(&mut doc, body, "p", &[]);
    // `:lang(en)` matches the inherited `en-GB`; `:lang(en-GB)` matches exactly;
    // `:lang(fr)` does not match.
    for (selector, expected) in [
        (":lang(en)", true),
        (":lang(en-gb)", true),
        (":lang(fr)", false),
    ] {
        assert_eq!(
            parse_selectors(selector).matches(&doc, target),
            expected,
            "{selector}"
        );
    }
    let styles = megi_css::resolve_document_styles_with_viewport(
        &doc,
        Some(":lang(fr) { width: 1px; } :lang(en) { width: 9px; }"),
        800.0,
        600.0,
    );
    assert_eq!(styles.get(&target).expect("style").width, Length::Px(9.0));
}

#[test]
fn lang_pseudo_class_accepts_a_range_list() {
    // Selectors Level 4 §12.3 allows a comma-separated list; before this test the parser
    // kept only the first range, so `:lang(fr, en)` silently ignored `en`.
    let mut doc = Document::new();
    let root = doc.root();
    let html = append(&mut doc, root, "html", &[("lang", "en-GB")]);
    let target = append(&mut doc, html, "p", &[]);
    for (selector, expected) in [
        (":lang(fr, en)", true),
        (":lang(fr, \"en\")", true),
        (":lang(fr, de)", false),
        (":lang(EN)", true),
    ] {
        assert_eq!(
            parse_selectors(selector).matches(&doc, target),
            expected,
            "{selector}"
        );
    }
}

#[test]
fn link_pseudo_class_only_matches_hyperlinks() {
    // Selectors Level 4 §3.6.1: `:link` matches hyperlinks. Only `a` and `area` with an
    // `href` are hyperlinks in HTML (WHATWG HTML §4.5.1, §4.8.13); `link`, `base` and an
    // SVG `use` carry an `href` too but are not hyperlinks, so matching on the attribute
    // alone painted page metadata with `a:link` rules.
    let mut doc = Document::new();
    let root = doc.root();
    let html = append(&mut doc, root, "html", &[]);
    let head = append(&mut doc, html, "head", &[]);
    let anchor = append(&mut doc, html, "a", &[("href", "/a")]);
    let area = append(&mut doc, html, "area", &[("href", "/b")]);
    let no_href = append(&mut doc, html, "a", &[]);
    let stylesheet_link = append(&mut doc, head, "link", &[("href", "/s.css")]);
    let base = append(&mut doc, head, "base", &[("href", "/")]);
    let selector = parse_selectors(":link, :any-link");
    for (node, expected) in [
        (anchor, true),
        (area, true),
        (no_href, false),
        (stylesheet_link, false),
        (base, false),
    ] {
        assert_eq!(selector.matches(&doc, node), expected, "{node:?}");
    }
}

#[test]
fn standalone_viewport_units_resolve_in_computed_width() {
    // #1927: a standalone vw/vh length must reach the computed style resolved against
    // the viewport, not fall back to `auto`. The render pipeline wraps style collection
    // in with_calc_viewport; mirror that here so the thread-local viewport is set.
    let mut doc = Document::new();
    let root = doc.root();
    let html = append(&mut doc, root, "html", &[]);
    let body = append(&mut doc, html, "body", &[]);
    let target = append(&mut doc, body, "div", &[]);
    let styles = megi_css::with_calc_viewport(1024.0, 768.0, || {
        megi_css::resolve_document_styles_with_viewport(
            &doc,
            Some("div { width: 50vw; height: 25vh; }"),
            1024.0,
            768.0,
        )
    });
    let style = styles.get(&target).expect("style");
    assert_eq!(style.width, Length::Px(512.0));
    assert_eq!(style.height, Length::Px(192.0));
}

/// WHATWG HTML §15.2: `bgcolor` is a presentational hint. It must apply when nothing
/// else sets the property, lose to author declarations (including `style=""`) and beat
/// the UA stylesheet.
#[test]
fn presentational_bgcolor_is_applied_below_author_and_above_ua() {
    let orange = Color::parse("#ff6600").expect("valid hex color");
    let mut doc = Document::new();
    let root = doc.root();
    let html = append(&mut doc, root, "html", &[]);
    let body = append(&mut doc, html, "body", &[]);
    let hinted = append(&mut doc, body, "table", &[("bgcolor", "#ff6600")]);
    let authored = append(
        &mut doc,
        body,
        "table",
        &[("bgcolor", "#ff6600"), ("class", "authored")],
    );
    let inline = append(
        &mut doc,
        body,
        "table",
        &[
            ("bgcolor", "#ff6600"),
            ("style", "background-color: rgb(1, 2, 3)"),
        ],
    );

    let styles = megi_css::resolve_document_styles(
        &doc,
        Some(".authored { background-color: rgb(4, 5, 6); }"),
    );
    assert_eq!(styles[&hinted].background_color, orange);
    assert_eq!(
        styles[&authored].background_color,
        Color::parse("rgb(4, 5, 6)").expect("author color")
    );
    assert_eq!(
        styles[&inline].background_color,
        Color::parse("rgb(1, 2, 3)").expect("inline color")
    );

    let mut collection = megi_css::create_user_agent_style_collection();
    collection.add_css(
        "table { background-color: rgb(9, 9, 9); }",
        Origin::UserAgent,
    );
    let (ua_styles, _) = megi_css::resolve_document_styles_from_collection(&doc, &collection);
    assert_eq!(ua_styles[&hinted].background_color, orange);
}

/// WHATWG HTML §15.3.3 «the body element»: `background` is a presentational hint mapped to
/// `background-image`. Pages that predate CSS carry their whole decoration in it
/// (spacejam.com/1996 paints its starfield with `<body background="img/bg_stars.gif">`).
/// CSS Display 3 §2.7: `inline-flex` is an atomic inline-level box, so it must find
/// a box type the inline formatting context can treat as one item. Megi keeps the
/// `display` enum small and carries the flex flavour in `is_inline_flex`, exactly like
/// `inline-grid`; without this the element computed as `display: inline`, its children
/// flowed inline and a 300x150 image inside it inflated the line (live symptom:
/// iana.org's 16x16 `.rz-icon-sm` badges made every table row 186px tall).
#[test]
fn inline_flex_computes_as_an_atomic_inline_box() {
    let mut doc = Document::new();
    let root = doc.root();
    let html = append(&mut doc, root, "html", &[]);
    let span = append(&mut doc, html, "span", &[("class", "icon")]);

    let styles = megi_css::resolve_document_styles(&doc, Some(".icon { display: inline-flex; }"));
    assert_eq!(
        styles[&span].display,
        Display::InlineBlock,
        "`inline-flex` must be an atomic inline-level box"
    );
    assert!(
        styles[&span].is_inline_flex,
        "the flex flavour has to survive on the computed style"
    );

    let styles = megi_css::resolve_document_styles(&doc, Some(".icon { display: inline-grid; }"));
    assert_eq!(styles[&span].display, Display::InlineBlock);
    assert!(styles[&span].is_inline_grid);
}

#[test]
fn presentational_background_on_body_sets_the_background_image() {
    let mut doc = Document::new();
    let root = doc.root();
    let html = append(&mut doc, root, "html", &[]);
    let body = append(
        &mut doc,
        html,
        "body",
        &[("background", "img/bg_stars.gif")],
    );

    let styles = megi_css::resolve_document_styles(&doc, Some(""));
    assert_eq!(
        styles[&body].background_image.as_deref(),
        Some("img/bg_stars.gif"),
        "the body background attribute must reach background-image"
    );

    // Author CSS wins over the hint, like every other presentational mapping.
    let styles = megi_css::resolve_document_styles(&doc, Some("body { background-image: none; }"));
    assert!(
        styles[&body].background_image.is_none(),
        "author `background-image: none` must override the attribute"
    );
}

/// WHATWG HTML §15.3.3: `text` on `<body>` is the document's default colour. A page that
/// sets a black background and red text must not paint black-on-black.
#[test]
fn presentational_text_on_body_sets_the_default_colour() {
    let mut doc = Document::new();
    let root = doc.root();
    let html = append(&mut doc, root, "html", &[]);
    let body = append(&mut doc, html, "body", &[("text", "#ff0000")]);

    let styles = megi_css::resolve_document_styles(&doc, Some(""));
    assert_eq!(
        styles[&body].color,
        Color::parse("#ff0000").expect("red"),
        "the text attribute is the body colour"
    );

    let styles = megi_css::resolve_document_styles(&doc, Some("body { color: blue; }"));
    assert_eq!(
        styles[&body].color,
        Color::parse("blue").expect("blue"),
        "author CSS wins"
    );
}

/// WHATWG HTML §15.2: the `width` content attribute on a table is a presentational hint
/// mapped to the `width` CSS property, overridden by author CSS.
#[test]
fn presentational_width_on_table_is_applied_below_author_css() {
    let mut doc = Document::new();
    let root = doc.root();
    let html = append(&mut doc, root, "html", &[]);
    let body = append(&mut doc, html, "body", &[]);
    let table = append(&mut doc, body, "table", &[("width", "85%")]);

    let styles = megi_css::resolve_document_styles(&doc, Some(""));
    assert_eq!(styles[&table].width, Length::Percent(85.0));

    let styles = megi_css::resolve_document_styles(&doc, Some("table { width: 50%; }"));
    assert_eq!(styles[&table].width, Length::Percent(50.0));
}

/// WHATWG HTML §15.2: `cellspacing` on a table is a presentational hint mapped to
/// `border-spacing`, overridden by author CSS.
#[test]
fn presentational_cellspacing_on_table_sets_border_spacing() {
    let mut doc = Document::new();
    let root = doc.root();
    let html = append(&mut doc, root, "html", &[]);
    let body = append(&mut doc, html, "body", &[]);
    let table = append(&mut doc, body, "table", &[("cellspacing", "5")]);

    let styles = megi_css::resolve_document_styles(&doc, Some(""));
    assert_eq!(styles[&table].border_spacing, (5.0, 5.0));

    let styles = megi_css::resolve_document_styles(&doc, Some("table { border-spacing: 1px; }"));
    assert_eq!(styles[&table].border_spacing, (1.0, 1.0));
}

/// WHATWG HTML §15.2: `cellpadding` on a table is a presentational hint mapped to
/// `padding` on the cells that belong to it, overridden by author CSS.
#[test]
fn presentational_cellpadding_on_table_pads_descendant_cells() {
    let mut doc = Document::new();
    let root = doc.root();
    let html = append(&mut doc, root, "html", &[]);
    let body = append(&mut doc, html, "body", &[]);
    let table = append(&mut doc, body, "table", &[("cellpadding", "8")]);
    let row = append(&mut doc, table, "tr", &[]);
    let td = append(&mut doc, row, "td", &[]);
    let th = append(&mut doc, row, "th", &[]);

    let styles = megi_css::resolve_document_styles(&doc, Some(""));
    for cell in [td, th] {
        let padding = styles[&cell].padding;
        assert_eq!(padding.top, Length::Px(8.0), "cell {cell:?} top padding");
        assert_eq!(
            padding.right,
            Length::Px(8.0),
            "cell {cell:?} right padding"
        );
        assert_eq!(
            padding.bottom,
            Length::Px(8.0),
            "cell {cell:?} bottom padding"
        );
        assert_eq!(padding.left, Length::Px(8.0), "cell {cell:?} left padding");
    }

    let styles = megi_css::resolve_document_styles(&doc, Some("td { padding: 2px; }"));
    assert_eq!(styles[&td].padding.left, Length::Px(2.0));
    assert_eq!(styles[&th].padding.left, Length::Px(8.0));
}

/// WHATWG HTML §15.2: `cellpadding` applies to the cells that belong to the table that
/// carries the attribute; a nested table without it keeps the UA padding.
#[test]
fn presentational_cellpadding_does_not_leak_into_nested_table() {
    let mut doc = Document::new();
    let root = doc.root();
    let html = append(&mut doc, root, "html", &[]);
    let body = append(&mut doc, html, "body", &[]);
    let outer = append(&mut doc, body, "table", &[("cellpadding", "8")]);
    let outer_row = append(&mut doc, outer, "tr", &[]);
    let outer_td = append(&mut doc, outer_row, "td", &[]);
    let inner = append(&mut doc, outer_td, "table", &[]);
    let inner_row = append(&mut doc, inner, "tr", &[]);
    let inner_td = append(&mut doc, inner_row, "td", &[]);

    let styles = megi_css::resolve_document_styles(&doc, Some(""));
    assert_eq!(styles[&outer_td].padding.left, Length::Px(8.0));
    assert_eq!(styles[&inner_td].padding.left, Length::Px(1.0));
}

/// WHATWG HTML §15.2: non-numeric or negative table spacing values are ignored, so the
/// UA defaults apply unchanged.
#[test]
fn presentational_table_spacing_ignores_invalid_values() {
    let mut doc = Document::new();
    let root = doc.root();
    let html = append(&mut doc, root, "html", &[]);
    let body = append(&mut doc, html, "body", &[]);
    let table = append(
        &mut doc,
        body,
        "table",
        &[("cellspacing", "-1"), ("cellpadding", "abc")],
    );
    let row = append(&mut doc, table, "tr", &[]);
    let td = append(&mut doc, row, "td", &[]);

    let styles = megi_css::resolve_document_styles(&doc, Some(""));
    assert_eq!(styles[&table].border_spacing, (2.0, 2.0));
    assert_eq!(styles[&td].padding.left, Length::Px(1.0));
}

/// WHATWG HTML §15.3.1 / §15.2: `<center>` is a UA `display:block; text-align:center`
/// box; legacy layout centres a child table through auto horizontal margins.
#[test]
fn center_ua_style_centers_child_table() {
    let mut doc = Document::new();
    let root = doc.root();
    let html = append(&mut doc, root, "html", &[]);
    let body = append(&mut doc, html, "body", &[]);
    let center = append(&mut doc, body, "center", &[]);
    let table = append(&mut doc, center, "table", &[("width", "50%")]);

    let styles = megi_css::resolve_document_styles(&doc, Some(""));
    assert_eq!(styles[&center].display, Display::Block);
    assert_eq!(styles[&center].text_align, TextAlign::Center);
    assert_eq!(styles[&table].margin.left, Length::Auto);
    assert_eq!(styles[&table].margin.right, Length::Auto);
}

/// WHATWG HTML §15.3.3: the legacy `align` attribute on a table cell is a
/// presentational hint mapped to `text-align`. The mapping is ASCII case-insensitive,
/// only `left`/`right`/`center`/`justify` are keywords (an invalid value produces no
/// declaration, so the UA default applies) and author CSS wins over the hint.
#[test]
fn presentational_align_on_cell_maps_to_text_align() {
    let mut doc = Document::new();
    let root = doc.root();
    let html = append(&mut doc, root, "html", &[]);
    let body = append(&mut doc, html, "body", &[]);
    let table = append(&mut doc, body, "table", &[]);
    let row = append(&mut doc, table, "tr", &[]);
    let right = append(&mut doc, row, "td", &[("align", "right")]);
    let upper = append(&mut doc, row, "td", &[("align", "CENTER")]);
    let justify = append(&mut doc, row, "th", &[("align", "justify")]);
    let invalid = append(&mut doc, row, "td", &[("align", "middle")]);
    let empty = append(&mut doc, row, "td", &[("align", "")]);
    let authored = append(
        &mut doc,
        row,
        "td",
        &[("align", "right"), ("class", "authored")],
    );

    let styles = megi_css::resolve_document_styles(&doc, Some(".authored { text-align: center; }"));
    assert_eq!(styles[&right].text_align, TextAlign::Right);
    assert_eq!(styles[&upper].text_align, TextAlign::Center);
    // The hint outranks the UA `th { text-align: center }`.
    assert_eq!(styles[&justify].text_align, TextAlign::Justify);
    assert_eq!(styles[&invalid].text_align, TextAlign::Left);
    assert_eq!(styles[&empty].text_align, TextAlign::Left);
    assert_eq!(styles[&authored].text_align, TextAlign::Center);
}

/// WHATWG HTML §15.3.3: `align` on a row or row group applies to the cells it
/// contains, because the attribute is not inherited as an attribute but the resulting
/// `text-align` reaches every cell. A cell's own hint wins over its ancestors'.
#[test]
fn presentational_align_does_not_leak_into_nested_table() {
    let mut doc = Document::new();
    let root = doc.root();
    let html = append(&mut doc, root, "html", &[]);
    let body = append(&mut doc, html, "body", &[]);
    let outer = append(&mut doc, body, "table", &[]);
    let outer_row = append(&mut doc, outer, "tr", &[("align", "right")]);
    let outer_td = append(&mut doc, outer_row, "td", &[]);
    let inner = append(&mut doc, outer_td, "table", &[]);
    let inner_row = append(&mut doc, inner, "tr", &[]);
    let inner_td = append(&mut doc, inner_row, "td", &[]);
    let inner_th = append(&mut doc, inner_row, "th", &[]);

    let styles = megi_css::resolve_document_styles(&doc, Some(""));
    assert_eq!(styles[&outer_td].text_align, TextAlign::Right);
    assert_eq!(styles[&inner_td].text_align, TextAlign::Left);
    // The UA `th { text-align: center }` still applies inside the nested table.
    assert_eq!(styles[&inner_th].text_align, TextAlign::Center);
}
