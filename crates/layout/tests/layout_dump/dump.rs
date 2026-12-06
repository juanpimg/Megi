//! Test-only layout-tree dumper for the `.megi-layout-dump` fixture harness.
//!
//! This module is compiled only into the `layout_dump` integration test; it is
//! deliberately not part of the `megi-layout` public API because the dump text is
//! a debugging/testing aid, not a paint contract.
//!
//! Output format: one line per box, two spaces of indent per depth level.
//!
//! ```text
//! layout 800x600
//! block html rect 0.00,0.00, 800.00x600.00
//!   block body rect 8.00,8.00, 784.00x584.00
//!     text "hi" rect 8.00,8.00, 12.00x16.00
//! ```
//!
//! * `kind` is the [`BoxType`] class (`block`, `inline`, `anon-block`, `text`,
//!   `line`, `inline-block`, `replaced`, table parts, ...).
//! * `label` is the element's local name, the quoted text fragment, or the
//!   anonymous artifact's name.
//! * `rect` is the **content** rectangle in absolute coordinates, rounded to
//!   1/100 px (negative zero normalised) so the dump is byte-stable.
//! * flags are appended in a fixed order: `float:<side>`, `position:<used>`,
//!   `fc:<formatting context>` (`flex`, `grid`, `table`, `bfc`), `pseudo`.
//!
//! Determinism: the caller controls the viewport and measurer; the harness in
//! `main.rs` fixes both (800x600, bundled fonts, no network).

use megi_core::Document;
use megi_css::{Display, Float, Position};
use megi_layout::{BoxType, LayoutBox, Rect};

/// Dumps `root` and its descendants as a stable indented tree.
pub(crate) fn dump_layout_tree(doc: &Document, root: &LayoutBox, viewport: Rect) -> String {
    let mut out = String::new();
    out.push_str(&format!("layout {}x{}\n", viewport.width, viewport.height));
    dump_box(doc, root, 0, &mut out);
    out
}

fn dump_box(doc: &Document, node: &LayoutBox, depth: usize, out: &mut String) {
    for _ in 0..depth {
        out.push_str("  ");
    }
    out.push_str(kind(&node.box_type));
    out.push(' ');
    out.push_str(&label(doc, node));
    let rect = node.dimensions.content;
    out.push_str(&format!(
        " rect {},{}, {}x{}",
        number(rect.x),
        number(rect.y),
        number(rect.width),
        number(rect.height)
    ));
    for flag in flags(node) {
        out.push(' ');
        out.push_str(&flag);
    }
    out.push('\n');
    for child in &node.children {
        dump_box(doc, child, depth + 1, out);
    }
}

/// `BoxType` class name used in the dump.
fn kind(box_type: &BoxType) -> &'static str {
    match box_type {
        BoxType::BlockNode(_) => "block",
        BoxType::InlineNode(_) => "inline",
        BoxType::AnonymousBlock => "anon-block",
        BoxType::TextNode(_) => "text",
        BoxType::LineBox => "line",
        BoxType::LineBreak => "line-break",
        BoxType::InlineBlock(_) => "inline-block",
        BoxType::Replaced(_) => "replaced",
        BoxType::Table(_) => "table",
        BoxType::InlineTable(_) => "inline-table",
        BoxType::TableRowGroup(_) => "table-row-group",
        BoxType::TableRow(_) => "table-row",
        BoxType::TableCell(_) => "table-cell",
        BoxType::TableCaption(_) => "table-caption",
        BoxType::TableColumn(_) => "table-column",
        BoxType::AnonymousTableRow => "anon-table-row",
        BoxType::AnonymousTableCell => "anon-table-cell",
    }
}

/// Human label: element local name, quoted text, or artifact name.
fn label(doc: &Document, node: &LayoutBox) -> String {
    match &node.box_type {
        BoxType::TextNode(text) => format!("\"{}\"", escape_text(text)),
        BoxType::AnonymousBlock => "anonymous".to_string(),
        BoxType::LineBox => "line".to_string(),
        BoxType::LineBreak => "br".to_string(),
        BoxType::AnonymousTableRow => "anonymous".to_string(),
        BoxType::AnonymousTableCell => "anonymous".to_string(),
        _ => node
            .node_id()
            .and_then(|id| doc.node(id).as_element())
            .map(|element| element.local_name.clone())
            .unwrap_or_else(|| "unknown".to_string()),
    }
}

/// Escapes a text fragment so it stays on one line and round-trips visually.
fn escape_text(text: &str) -> String {
    let mut escaped = String::with_capacity(text.len());
    for ch in text.chars() {
        match ch {
            '\\' => escaped.push_str("\\\\"),
            '"' => escaped.push_str("\\\""),
            '\n' => escaped.push_str("\\n"),
            '\r' => escaped.push_str("\\r"),
            '\t' => escaped.push_str("\\t"),
            _ => escaped.push(ch),
        }
    }
    escaped
}

/// Key box flags in a fixed order.
fn flags(node: &LayoutBox) -> Vec<String> {
    let mut flags = Vec::new();
    match node.float_side {
        Float::None => {
            if node.is_float {
                flags.push("float:yes".to_string());
            }
        }
        Float::Left => flags.push("float:left".to_string()),
        Float::Right => flags.push("float:right".to_string()),
    }
    match node.position {
        Position::Static => {}
        Position::Relative => flags.push("position:relative".to_string()),
        Position::Absolute => flags.push("position:absolute".to_string()),
        Position::Fixed => flags.push("position:fixed".to_string()),
        Position::Sticky => flags.push("position:sticky".to_string()),
    }
    if let Some(context) = formatting_context(node) {
        flags.push(format!("fc:{context}"));
    }
    if node.is_pseudo {
        flags.push("pseudo".to_string());
    }
    flags
}

/// Formatting context a box establishes, when it is not the default flow.
fn formatting_context(node: &LayoutBox) -> Option<&'static str> {
    let display = node.style().map(|style| style.display);
    match display {
        Some(Display::Flex) => return Some("flex"),
        Some(Display::Grid) => return Some("grid"),
        _ => {}
    }
    if node.is_table_part() {
        return Some("table");
    }
    if node.is_block() {
        // CSS 2.2 §9.4.1: floats, absolutely positioned boxes, inline-blocks,
        // table cells/captions and `overflow` other than visible establish a BFC.
        let bfc = node.is_float
            || matches!(node.position, Position::Absolute | Position::Fixed)
            || matches!(
                display,
                Some(
                    Display::FlowRoot
                        | Display::InlineBlock
                        | Display::TableCell
                        | Display::TableCaption
                )
            )
            || node.style().is_some_and(|style| {
                style.overflow_x.establishes_bfc() || style.overflow_y.establishes_bfc()
            });
        if bfc {
            return Some("bfc");
        }
    }
    None
}

/// Rounds to 1/100 px and normalises negative zero for byte-stable output.
fn number(value: f32) -> String {
    let rounded = (value * 100.0).round() / 100.0;
    let value = if rounded == 0.0 { 0.0 } else { rounded };
    format!("{value:.2}")
}
