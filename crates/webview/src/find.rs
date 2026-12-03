//! Find-in-page: which painted rectangles hold an occurrence of the query.
//!
//! The shell highlights matches over the frame it already has, so the search
//! works on the committed document and its hit regions instead of re-running
//! layout. WHATWG HTML does not specify the UI; browsers report one match per
//! occurrence in reading order, which is the contract kept here.

use megi_core::{Document, NodeId};
use megi_display::{HitKind, HitRegion};

/// One occurrence of the query in the painted page.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FindMatch {
    /// Text node that holds the occurrence.
    pub node: NodeId,
    /// Painted rectangle of the line that holds it, in viewport CSS pixels.
    ///
    /// Text runs are recorded per line, so a match on a wrapped line highlights
    /// the whole line: browsers narrow it to the glyphs, which would need the
    /// advance widths this layer does not keep.
    pub rect: megi_core::geometry::Rect,
}

/// Collects the occurrences of `query` in `document`, in reading order.
///
/// Matching is case-insensitive and literal (no regular expressions), which is
/// what the shell's find bar offers.
pub fn find_matches(document: &Document, regions: &[HitRegion], query: &str) -> Vec<FindMatch> {
    find_matches_whole_word(document, regions, query, false)
}

/// True when `index` starts a word: the character before is not alphanumeric
/// and not an underscore, which is what browsers treat as a word boundary.
fn starts_a_word(text: &str, index: usize) -> bool {
    match text[..index].chars().next_back() {
        Some(previous) => !previous.is_alphanumeric() && previous != '_',
        None => true,
    }
}

/// True when the occurrence at `index` ends a word.
fn ends_a_word(text: &str, index: usize, len: usize) -> bool {
    match text[index + len..].chars().next() {
        Some(next) => !next.is_alphanumeric() && next != '_',
        None => true,
    }
}

/// Collects the occurrences of `query`, optionally requiring whole words.
///
/// `whole_word` keeps an occurrence only when it is bounded by non-word
/// characters on both sides, the way the shell's "whole word" option asks.
pub fn find_matches_whole_word(
    document: &Document,
    regions: &[HitRegion],
    query: &str,
    whole_word: bool,
) -> Vec<FindMatch> {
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
        // Hit regions name the element that painted the run, not the text node
        // (`HitRegion::node_id` documents that), so the line boxes hang off the
        // nearest element ancestor.
        let Some(owner) = owning_element(document, node) else {
            continue;
        };
        let Some(rects) = lines.get(&owner) else {
            continue;
        };
        let mut offset = 0;
        while let Some(position) = text[offset..].find(&needle) {
            let index = offset + position;
            if whole_word
                && !(starts_a_word(&text, index) && ends_a_word(&text, index, needle.len()))
            {
                offset = index + needle.len();
                continue;
            }
            // Later occurrences on the same node reuse the line boxes in order,
            // so a wrapped paragraph highlights each line once per occurrence.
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

/// Nearest element ancestor of `node`, which is the id the hit regions carry.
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

/// Index of the occurrence that starts at `offset`, used to pick a line box.
fn found_in_node(text: &str, needle: &str, offset: usize) -> usize {
    text[..offset].matches(needle).count()
}

/// Painted line rectangles per text node, ordered top to bottom.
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

impl crate::WebView {
    /// Occurrences of `query` in the committed page, in reading order.
    ///
    /// The shell highlights them over the frame it already paints, so this never
    /// re-runs layout.
    #[must_use]
    pub fn find(&self, query: &str) -> Vec<FindMatch> {
        self.find_whole_word(query, false)
    }

    /// Find with the shell's "whole word" option.
    pub fn find_whole_word(&self, query: &str, whole_word: bool) -> Vec<FindMatch> {
        let Some(frame) = self.frame.as_ref() else {
            return Vec::new();
        };
        find_matches_whole_word(&frame.document, &frame.hit_regions, query, whole_word)
    }
}
