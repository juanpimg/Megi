//! Find-in-page: which painted rectangles hold an occurrence of the query.
//!
//! The shell highlights matches over the frame it already has, so the search
//! works on the committed document and its hit regions instead of re-running
//! layout. WHATWG HTML does not specify the UI; browsers report one match per
//! occurrence in reading order, which is the contract kept here.

use megi_core::{Document, NodeId};
use megi_display::{HitKind, HitRegion};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FindMatch {
    pub node: NodeId,
    /// Painted rectangle of the line that holds it, in viewport CSS pixels.
    ///
    /// Text runs are recorded per line, so a match on a wrapped line highlights
    /// the whole line: browsers narrow it to the glyphs, which would need the
    /// advance widths this layer does not keep.
    pub rect: megi_core::geometry::Rect,
}

pub fn find_matches(document: &Document, regions: &[HitRegion], query: &str) -> Vec<FindMatch> {
    let needle = query.trim().to_lowercase();
    if needle.is_empty() {
        return Vec::new();
    }
    let lines = line_rects(regions);
    let mut found = Vec::new();
    for node in document.descendants_inclusive(document.root()) {
        if !matches!(document.node(node).kind, megi_core::NodeKind::Text(_)) {
            continue;
        }
        let text = document.text_content(node).to_lowercase();

        let Some(owner) = owning_element(document, node) else {
            continue;
        };
        let Some(rects) = lines.get(&owner) else {
            continue;
        };
        let mut offset = 0;
        while let Some(position) = text[offset..].find(&needle) {
            let index = offset + position;

            let rect = rects[(found_in_node(&text, &needle, index)).min(rects.len() - 1)];
            found.push(FindMatch { node, rect });
            offset = index + needle.len();
        }
    }
    found.sort_by(|a, b| {
        (a.rect.y, a.rect.x)
            .partial_cmp(&(b.rect.y, b.rect.x))
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    found
}

fn owning_element(document: &Document, node: NodeId) -> Option<NodeId> {
    let mut current = document.node(node).parent?;
    loop {
        let candidate = document.node(current);
        if matches!(candidate.kind, megi_core::NodeKind::Element(_)) {
            return Some(current);
        }
        current = candidate.parent?;
    }
}

fn found_in_node(text: &str, needle: &str, offset: usize) -> usize {
    text[..offset].matches(needle).count()
}

fn line_rects(
    regions: &[HitRegion],
) -> std::collections::HashMap<NodeId, Vec<megi_core::geometry::Rect>> {
    let mut lines: std::collections::HashMap<NodeId, Vec<megi_core::geometry::Rect>> =
        std::collections::HashMap::new();
    for region in regions {
        if region.kind != HitKind::Text {
            continue;
        }
        let Some(node) = region.node_id else { continue };
        lines.entry(node).or_default().push(region.rect);
    }
    for rects in lines.values_mut() {
        rects.sort_by(|a, b| {
            (a.y, a.x)
                .partial_cmp(&(b.y, b.x))
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        rects.dedup();
    }
    lines
}
