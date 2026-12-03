//! WHATWG HTML §15.2: legacy presentational attributes mapped to CSS declarations.
//!
//! Kept in a sized submodule of `chunk1` so the cascade facade and this mapping both stay
//! under the architecture file-size cap.

#[allow(unused_imports)]
use super::*;
use crate::shorthand::expand_declarations;

/// WHATWG HTML §15.2: maps legacy presentational attributes to CSS declarations.
///
/// Only the hints needed for real-site parity are implemented: `bgcolor` on the legacy
/// colourable elements, `width` on `<table>`, cells and columns, `cellspacing` /
/// `cellpadding` on `<table>`, `align` on table cells, rows and row groups
/// (WHATWG HTML §15.3.3), and the `<font>` element's `color`/`face`/`size`
/// (§15.3.2). Values are validated before being turned into CSS text, so a
/// hostile attribute cannot inject extra declarations.
pub(crate) fn presentational_declarations(doc: &Document, node_id: NodeId) -> Vec<Declaration> {
    let Some(element) = doc.node(node_id).as_element() else {
        return Vec::new();
    };
    if element.namespace != megi_core::Namespace::Html {
        return Vec::new();
    }
    let mut declarations = Vec::with_capacity(2);
    let colourable = matches!(
        element.local_name.as_str(),
        "body" | "table" | "thead" | "tbody" | "tfoot" | "tr" | "td" | "th"
    );
    if colourable
        && let Some(value) = element.get_attribute("bgcolor")
        && let Some(colour) = crate::properties::Color::parse(value)
    {
        // Canonical `#rrggbb` keeps the generated declaration independent of the
        // attribute spelling (`#abc`, named colours, ...).
        let css = format!(
            "background-color: #{:02x}{:02x}{:02x}",
            colour.r, colour.g, colour.b
        );
        declarations.extend(crate::parser::parse_list_of_declarations(&css));
    }
    // WHATWG HTML §15.3.3 «the body element»: `background` is a presentational hint that
    // maps to `background-image`, and `text` to the document's default colour. Both are how
    // 1996-era pages paint themselves — spacejam.com/1996 carries its starfield only in
    // `<body background="img/bg_stars.gif">` — and CSS Backgrounds §2.11.2 then propagates
    // the body's background to the canvas, so the image fills the viewport.
    if element.local_name == "body" {
        if let Some(value) = element
            .get_attribute("background")
            .map(str::trim)
            .filter(|value| !value.is_empty())
        {
            // The attribute is page data: escape it so it cannot close the `url()` string
            // and inject declarations (`background="x") ; color: red`).
            let escaped = value
                .replace('\\', "\\\\")
                .replace('"', "\\\"")
                .replace(['\n', '\r'], "");
            let css = format!("background-image: url(\"{escaped}\")");
            declarations.extend(crate::parser::parse_list_of_declarations(&css));
        }
        if let Some(colour) = element
            .get_attribute("text")
            .and_then(crate::properties::Color::parse)
        {
            let css = format!("color: #{:02x}{:02x}{:02x}", colour.r, colour.g, colour.b);
            declarations.extend(crate::parser::parse_list_of_declarations(&css));
        }
    }
    // WHATWG HTML §15.3.1: `link` on `<body>` sets the colour of (unvisited) links
    // in the document. Megi resolves presentational hints per element, so an `<a>`
    // resolves the hint against its nearest ancestor `<body>`. `vlink`/`alink` need
    // visited/active state that the cascade does not track yet and are left as a
    // follow-up.
    if element.local_name == "a"
        && let Some(colour) = body_link_color(doc, node_id)
    {
        let css = format!("color: #{:02x}{:02x}{:02x}", colour.r, colour.g, colour.b);
        declarations.extend(crate::parser::parse_list_of_declarations(&css));
    }
    // WHATWG HTML §15.3.7: `width` on a table, table cell or column box maps to the
    // `width` property. Cells matter for the automatic table layout: `<td width="25%">`
    // reserves a quarter of the table (§17.5.2.2).
    if matches!(
        element.local_name.as_str(),
        "table" | "td" | "th" | "col" | "colgroup"
    ) && let Some(value) = element.get_attribute("width")
        && let Some(css_value) = presentational_length(value)
    {
        let css = format!("width: {css_value}");
        declarations.extend(crate::parser::parse_list_of_declarations(&css));
    }
    // WHATWG HTML §15.2.1/§15.3: `hspace`/`vspace` on replaced elements map to
    // horizontal/vertical margins (pixels).
    if matches!(element.local_name.as_str(), "applet" | "object") {
        for (name, properties) in [
            ("hspace", ["margin-left", "margin-right"]),
            ("vspace", ["margin-top", "margin-bottom"]),
        ] {
            if let Some(pixels) = element.get_attribute(name).and_then(presentational_pixels) {
                let css = properties
                    .iter()
                    .map(|property| format!("{property}: {pixels}px"))
                    .collect::<Vec<_>>()
                    .join("; ");
                declarations.extend(crate::parser::parse_list_of_declarations(&css));
            }
        }
    }
    // WHATWG HTML §15.2.6: `width`/`height` on `<img>` are presentational hints.
    // Applying them in the cascade keeps the author's `width:100%` / `height:auto`
    // winning (0-specificity hints sit below author rules); treating an explicit
    // `height: auto` as "unset" in a post-cascade pass distorted aspect ratios.
    if element.local_name == "img" {
        for name in ["width", "height"] {
            if let Some(value) = element.get_attribute(name)
                && let Some(pixels) = presentational_pixels(value)
                && pixels > 0.0
            {
                let css = format!("{name}: {}px", pixels.round() as u32);
                declarations.extend(crate::parser::parse_list_of_declarations(&css));
            }
        }
        // WHATWG HTML §15.2.1/§15.3: `hspace`/`vspace` on replaced elements map to
        // horizontal/vertical margins (pixels).
        for (name, properties) in [
            ("hspace", ["margin-left", "margin-right"]),
            ("vspace", ["margin-top", "margin-bottom"]),
        ] {
            if let Some(pixels) = element.get_attribute(name).and_then(presentational_pixels) {
                let css = properties
                    .iter()
                    .map(|property| format!("{property}: {pixels}px"))
                    .collect::<Vec<_>>()
                    .join("; ");
                declarations.extend(crate::parser::parse_list_of_declarations(&css));
            }
        }
        // WHATWG HTML §15.2.6: `border` on `<img>` is a presentational hint mapped to
        // `border-width` (browsers paint it as a solid border).
        if let Some(value) = element.get_attribute("border")
            && let Some(pixels) = presentational_pixels(value)
            && pixels >= 0.0
        {
            let css = format!("border: {}px solid", pixels.round() as u32);
            declarations.extend(expand_declarations(
                &crate::parser::parse_list_of_declarations(&css),
            ));
        }
        // WHATWG HTML §15.3.2: `align` on `<img>` is a presentational hint. `left`
        // and `right` float the image; `top`/`middle`/`bottom` set `vertical-align`.
        if let Some(value) = element.get_attribute("align") {
            let value = value.trim();
            if value.len() <= 6 {
                let css = match value.to_ascii_lowercase().as_str() {
                    "left" => Some("float: left"),
                    "right" => Some("float: right"),
                    "top" => Some("vertical-align: top"),
                    "middle" => Some("vertical-align: middle"),
                    "bottom" => Some("vertical-align: bottom"),
                    _ => None,
                };
                if let Some(css) = css {
                    declarations.extend(crate::parser::parse_list_of_declarations(css));
                }
            }
        }
    }
    // WHATWG HTML §3.2.6.5/§15.3: `dir=auto` (and `<bdi>` without `dir`) take the
    // direction of the first strong character in their text content. The UA sheet
    // already maps literal `dir=ltr|rtl`; `auto` needs the rendered text.
    let dir_attribute = element.get_attribute("dir").map(str::trim);
    let auto = dir_attribute.is_some_and(|value| value.eq_ignore_ascii_case("auto"))
        || (element.local_name == "bdi" && dir_attribute.is_none());
    if auto && let Some(direction) = auto_direction(doc, node_id) {
        let css = format!("direction: {direction}");
        declarations.extend(crate::parser::parse_list_of_declarations(&css));
    }
    // WHATWG HTML §15.3.2: `<font>` is the pre-CSS typesetting element. `color`
    // maps to `color`, `face` to `font-family` and `size` to the legacy size
    // keywords. Pages from the table-layout era (68k.news, Hacker News mirrors,
    // personal home pages) carry their only typography this way, so without the
    // hints the same text renders at the initial 16px black.
    if element.local_name == "font" {
        if let Some(colour) = element
            .get_attribute("color")
            .and_then(crate::properties::Color::parse)
        {
            let css = format!("color: #{:02x}{:02x}{:02x}", colour.r, colour.g, colour.b);
            declarations.extend(crate::parser::parse_list_of_declarations(&css));
        }
        if let Some(font_size) = element
            .get_attribute("size")
            .and_then(legacy_font_size_keyword)
        {
            let css = format!("font-size: {font_size}");
            declarations.extend(crate::parser::parse_list_of_declarations(&css));
        }
        if let Some(font_family) = element.get_attribute("face").and_then(legacy_font_family) {
            let css = format!("font-family: {font_family}");
            declarations.extend(crate::parser::parse_list_of_declarations(&css));
        }
    }
    // WHATWG HTML §15.2.3: `cellspacing` maps to `border-spacing` on the table box.
    if element.local_name == "table"
        && let Some(value) = element.get_attribute("cellspacing")
        && let Some(pixels) = presentational_pixels(value)
    {
        let css = format!("border-spacing: {pixels}px");
        declarations.extend(crate::parser::parse_list_of_declarations(&css));
    }
    // WHATWG HTML §15.2.4: `cellpadding` maps to `padding` on the `td`/`th` elements that
    // belong to the table. A cell resolves the hint against its *nearest* ancestor table,
    // so a nested table without the attribute keeps the UA padding.
    if matches!(element.local_name.as_str(), "td" | "th")
        && let Some(pixels) = cellpadding_from_ancestor_table(doc, node_id)
    {
        let css = format!("padding: {pixels}px");
        declarations.extend(expand_declarations(
            &crate::parser::parse_list_of_declarations(&css),
        ));
    }
    // WHATWG HTML §15.3.3: `align` on a table cell, row or row group maps to
    // `text-align`. The attribute itself is not inherited, so a cell without its own
    // `align` takes the hint from its nearest ancestor row or row group; a row or group
    // only honours its own attribute.
    if matches!(
        element.local_name.as_str(),
        "td" | "th" | "tr" | "thead" | "tbody" | "tfoot"
    ) {
        let is_cell = matches!(element.local_name.as_str(), "td" | "th");
        let align = element
            .get_attribute("align")
            .and_then(presentational_align)
            .or_else(|| {
                if is_cell {
                    cell_align_from_ancestor_row(doc, node_id)
                } else {
                    None
                }
            });
        if let Some(align) = align {
            let css = format!("text-align: {align}");
            declarations.extend(crate::parser::parse_list_of_declarations(&css));
        }
    }
    // WHATWG HTML §15.3.4: legacy `bordercolor` on table parts maps to
    // `border-color` (colour validation reuses the same parser as `bgcolor`).
    if matches!(
        element.local_name.as_str(),
        "table" | "tr" | "thead" | "tbody" | "tfoot" | "td" | "th"
    ) && let Some(value) = element.get_attribute("bordercolor")
        && let Some(colour) = crate::properties::Color::parse(value)
    {
        let css = format!(
            "border-color: #{:02x}{:02x}{:02x}",
            colour.r, colour.g, colour.b
        );
        declarations.extend(expand_declarations(
            &crate::parser::parse_list_of_declarations(&css),
        ));
    }
    // WHATWG HTML §15.3.8: legacy `border` on `<table>` sets its border width.
    // Browsers paint it as a solid border, so the shorthand is used instead of
    // `border-width` alone (which would keep the UA `border-style: none`).
    if element.local_name == "table"
        && let Some(value) = element.get_attribute("border")
        && let Some(pixels) = presentational_pixels(value)
        && pixels >= 0.0
    {
        let css = format!("border: {}px solid", pixels.round() as u32);
        declarations.extend(expand_declarations(
            &crate::parser::parse_list_of_declarations(&css),
        ));
    }
    // WHATWG HTML §15.3.3: `valign` on a table cell, row or row group maps to
    // `vertical-align`. Like `align`, the hint is resolved per cell against its
    // nearest ancestor row or row group; rows and groups only honour their own
    // attribute, and a nested table stops the walk.
    if matches!(
        element.local_name.as_str(),
        "td" | "th" | "tr" | "thead" | "tbody" | "tfoot"
    ) {
        let is_cell = matches!(element.local_name.as_str(), "td" | "th");
        let valign = element
            .get_attribute("valign")
            .and_then(presentational_valign)
            .or_else(|| {
                if is_cell {
                    cell_valign_from_ancestor_row(doc, node_id)
                } else {
                    None
                }
            });
        if let Some(valign) = valign {
            let css = format!("vertical-align: {valign}");
            declarations.extend(crate::parser::parse_list_of_declarations(&css));
        }
    }
    declarations
}

/// HTML §3.2.6.5: direction of the first strong character in `node_id`'s content.
///
/// Subtrees that set their own `dir`, `<bdi>` elements and non-rendered or foreign
/// content (script/style/template/textarea/svg/math) do not contribute, matching the
/// "auto" directionality algorithm.
fn auto_direction(doc: &Document, node_id: NodeId) -> Option<&'static str> {
    let mut stack: Vec<NodeId> = doc.children(node_id).collect();
    stack.reverse();
    while let Some(id) = stack.pop() {
        let Some(node) = doc.try_node(id) else {
            continue;
        };
        if let Some(text) = node.as_text() {
            if let Some(direction) = text.chars().find_map(strong_direction) {
                return Some(direction);
            }
            continue;
        }
        let Some(element) = node.as_element() else {
            continue;
        };
        let name = element.local_name.as_str();
        let skip = element.get_attribute("dir").is_some()
            || matches!(
                name,
                "bdi" | "script" | "style" | "template" | "textarea" | "svg" | "math"
            );
        if skip {
            continue;
        }
        let children: Vec<NodeId> = doc.children(id).collect();
        for child in children.into_iter().rev() {
            stack.push(child);
        }
    }
    None
}

/// UAX #9 strong classes `R`/`AL` (RTL) and `L` (LTR); digits and marks are skipped.
fn strong_direction(ch: char) -> Option<&'static str> {
    let code = ch as u32;
    let arabic_digit = matches!(code, 0x0660..=0x0669 | 0x06F0..=0x06F9);
    if !arabic_digit
        && ch.is_alphabetic()
        && matches!(code, 0x0590..=0x08FF | 0xFB1D..=0xFDFF | 0xFE70..=0xFEFF)
    {
        return Some("rtl");
    }
    if ch.is_alphabetic() {
        return Some("ltr");
    }
    None
}

/// Maps the legacy `align` attribute of table parts to its `text-align` keyword.
///
/// WHATWG HTML §15.3.3 defines only `left`, `right`, `center` and `justify` (ASCII
/// case-insensitive); missing/unknown values produce no declaration, so the UA or author
/// alignment applies. The value is validated (and bounded) before being echoed into CSS
/// text, so the attribute cannot inject extra declarations.
fn presentational_align(value: &str) -> Option<&'static str> {
    let value = value.trim();
    // `justify` is the longest keyword (seven bytes); reject hostile values before
    // allocating the lowercased copy.
    if value.len() > 7 {
        return None;
    }
    match value.to_ascii_lowercase().as_str() {
        "left" => Some("left"),
        "right" => Some("right"),
        "center" => Some("center"),
        "justify" => Some("justify"),
        _ => None,
    }
}

/// Returns the `text-align` keyword of the nearest ancestor row or row group carrying a
/// valid `align` attribute.
///
/// WHATWG HTML §15.3.3: the hint belongs to the element that carries the attribute; a
/// browser reaches its cells through CSS inheritance, while Megi resolves hints per node,
/// so the cell resolves the ancestor hint explicitly. The walk stops at the enclosing
/// `<table>`: a nested table is a different table and keeps its own alignment.
fn cell_align_from_ancestor_row(doc: &Document, node_id: NodeId) -> Option<&'static str> {
    for ancestor in doc.ancestors(node_id) {
        let Some(node) = doc.try_node(ancestor) else {
            continue;
        };
        let Some(element) = node.as_element() else {
            continue;
        };
        if element.namespace != megi_core::Namespace::Html {
            continue;
        }
        match element.local_name.as_str() {
            "tr" | "thead" | "tbody" | "tfoot" => {
                if let Some(align) = element
                    .get_attribute("align")
                    .and_then(presentational_align)
                {
                    return Some(align);
                }
            }
            // Cells only inherit the hint from the table they belong to.
            "table" => return None,
            _ => {}
        }
    }
    None
}

/// Maps the legacy `<font size>` attribute to a CSS `font-size` keyword.
///
/// WHATWG HTML §15.3.2: values `1`…`7` are absolute legacy sizes, where `1` is
/// `x-small`, `3` (the default) is `medium` and `7` is `xxx-large`. A value with a
/// leading `+`/`-` is relative to the default size `3` and then clamped to `1…7`;
/// both spellings resolve to an *absolute* keyword, so a relative size inside a
/// larger parent does not scale with it (Chromium behaves the same way).
fn legacy_font_size_keyword(value: &str) -> Option<&'static str> {
    // Sizes are one digit plus an optional sign; anything longer is hostile input.
    let value = value.trim();
    if value.is_empty() || value.len() > 4 {
        return None;
    }
    let (relative, digits) = match value.as_bytes().first() {
        Some(b'+') => (true, &value[1..]),
        Some(b'-') => (true, &value[1..]),
        _ => (false, value),
    };
    let parsed: i64 = digits.parse().ok()?;
    let size = if !relative {
        parsed
    } else if value.starts_with('-') {
        3 - parsed
    } else {
        3 + parsed
    };
    Some(match size.clamp(1, 7) {
        1 => "x-small",
        2 => "small",
        3 => "medium",
        4 => "large",
        5 => "x-large",
        6 => "xx-large",
        _ => "xxx-large",
    })
}

/// Validates the legacy `<font face>` list and returns it ready for CSS.
///
/// WHATWG HTML §15.3.2: the attribute is a comma-separated list of family names.
/// Only plain family names are echoed back (letters, digits, spaces, hyphens and
/// underscores), so a hostile attribute cannot inject declarations; family names
/// that need quoting are dropped rather than emitted unquoted.
fn legacy_font_family(value: &str) -> Option<String> {
    let value = value.trim();
    if value.is_empty() || value.len() > 256 {
        return None;
    }
    let mut families = Vec::new();
    for family in value.split(',') {
        let family = family.trim();
        if family.is_empty() || family.len() > 64 {
            continue;
        }
        if !family
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, ' ' | '-' | '_'))
        {
            continue;
        }
        families.push(family);
        if families.len() == 8 {
            break;
        }
    }
    if families.is_empty() {
        None
    } else {
        Some(families.join(", "))
    }
}

/// Accepts the legacy length forms of `width` (a number of pixels or a percentage).
fn presentational_length(value: &str) -> Option<String> {
    let value = value.trim();
    if value.is_empty() || value.len() > 32 {
        return None;
    }
    let (number, suffix) = match value.strip_suffix('%') {
        Some(number) => (number, "%"),
        None => (value, "px"),
    };
    let parsed: f32 = number.parse().ok()?;
    if !parsed.is_finite() || parsed < 0.0 {
        return None;
    }
    Some(format!("{number}{suffix}"))
}

/// Parses a legacy non-negative pixel length (`cellspacing` / `cellpadding`).
///
/// HTML §15.2.3 restricts both attributes to non-negative integers, but real pages also
/// carry fractional values; accept any finite non-negative number and reject everything
/// else so the UA defaults apply. The attribute is not echoed back into CSS text, so the
/// formatting cannot be abused to inject declarations.
fn presentational_pixels(value: &str) -> Option<f32> {
    let value = value.trim();
    if value.is_empty() || value.len() > 32 {
        return None;
    }
    let parsed: f32 = value.parse().ok()?;
    if !parsed.is_finite() || parsed < 0.0 {
        return None;
    }
    Some(parsed)
}

/// Returns the `cellpadding` of the nearest ancestor `<table>`, if any.
///
/// WHATWG HTML §15.2.4: the attribute applies to the cells that belong to the table. A
/// nested table is a different table, so its cells keep the UA padding instead of
/// inheriting the outer attribute.
fn cellpadding_from_ancestor_table(doc: &Document, node_id: NodeId) -> Option<f32> {
    for ancestor in doc.ancestors(node_id) {
        let Some(node) = doc.try_node(ancestor) else {
            continue;
        };
        let Some(element) = node.as_element() else {
            continue;
        };
        if element.namespace == megi_core::Namespace::Html && element.local_name == "table" {
            return element
                .get_attribute("cellpadding")
                .and_then(presentational_pixels);
        }
    }
    None
}

/// Inserts presentational hints into the cascade winner map before inline styles.
///
/// The dedicated origin tier (between UA and user/author) makes author declarations and
/// `!important` win without touching specificity or inline-style ordering.
pub(crate) fn apply_presentational_hints<'a>(
    hints: &'a [Declaration],
    best: &mut HashMap<&'a str, MatchedDeclaration<'a>, FastBuildHasher>,
) {
    for (declaration_order, declaration) in hints.iter().enumerate() {
        let candidate = MatchedDeclaration {
            declaration,
            origin_importance: CascadeOriginImportance::PresentationalHint,
            layer_rank: UNLAYERED_LAYER,
            specificity: Specificity::new(0, 0, 0),
            source_order: 0,
            declaration_order: declaration_order as u32,
        };
        match best.entry(declaration.name.as_str()) {
            std::collections::hash_map::Entry::Occupied(mut occupied) => {
                if candidate > *occupied.get() {
                    occupied.insert(candidate);
                }
            }
            std::collections::hash_map::Entry::Vacant(vacant) => {
                vacant.insert(candidate);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn presentational_pixels_accepts_non_negative_numbers() {
        for (value, expected) in [
            ("0", 0.0),
            ("5", 5.0),
            (" 8 ", 8.0),
            ("5.5", 5.5),
            ("1e2", 100.0),
        ] {
            assert_eq!(presentational_pixels(value), Some(expected), "{value:?}");
        }
    }

    #[test]
    fn presentational_pixels_rejects_invalid_values() {
        for value in ["", "  ", "-1", "-0.5", "abc", "5px", "NaN", "inf", "0x10"] {
            assert_eq!(presentational_pixels(value), None, "{value:?}");
        }
        let too_long = "1".repeat(33);
        assert_eq!(presentational_pixels(&too_long), None);
    }
}
