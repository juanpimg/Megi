//! Which codepoints a page can actually draw (CSS Fonts 4 §4.5).
//!
//! `@font-face` subsets declare the range they cover; asking the document which codepoints it
//! contains lets the loader drop the subsets it could never use instead of downloading them.

use megi_core::Document;

/// Upper bound on the codepoints tracked per document, so a giant page stays linear.
const MAX_CODEPOINTS: usize = 65_536;

/// Codepoints the document can actually draw with, as inclusive intervals.
///
/// An empty vector means "no text at all", which disables filtering rather than dropping
/// every subset.
pub(super) fn used_codepoint_ranges(document: &Document) -> Vec<(u32, u32)> {
    let mut seen = std::collections::BTreeSet::new();
    for id in document.descendants(document.root()) {
        // Only text nodes carry drawn glyphs; `text_content` returns `""` for everything else.
        for ch in document.text_content(id).chars() {
            if ch.is_whitespace() {
                continue;
            }
            seen.insert(ch as u32);
            if seen.len() >= MAX_CODEPOINTS {
                break;
            }
        }
        if seen.len() >= MAX_CODEPOINTS {
            break;
        }
    }
    let mut ranges: Vec<(u32, u32)> = Vec::new();
    for code in seen {
        match ranges.last_mut() {
            Some((_, end)) if *end + 1 == code => *end = code,
            _ => ranges.push((code, code)),
        }
    }
    ranges
}

/// Whether any codepoint in `used` falls inside one of `ranges` (both inclusive).
pub(super) fn ranges_intersect(ranges: &[(u32, u32)], used: &[(u32, u32)]) -> bool {
    ranges.iter().any(|&(start, end)| {
        used.iter()
            .any(|&(u_start, u_end)| start <= u_end && u_start <= end)
    })
}

#[cfg(test)]
mod tests {
    use super::{ranges_intersect, used_codepoint_ranges};
    use megi_core::{Document, Namespace};

    #[test]
    fn a_contiguous_run_becomes_one_interval() {
        let mut doc = Document::new();
        let root = doc.root();
        let body = doc.create_element(Namespace::Html, "body", Vec::new());
        doc.append_child(root, body);
        let text = doc.create_text_node("abc");
        doc.append_child(body, text);
        assert_eq!(used_codepoint_ranges(&doc), vec![(0x61, 0x63)]);
    }

    #[test]
    fn a_document_without_text_reports_no_ranges() {
        let doc = Document::new();
        assert!(used_codepoint_ranges(&doc).is_empty());
    }

    #[test]
    fn ranges_intersect_is_inclusive() {
        assert!(!ranges_intersect(&[(0x400, 0x4FF)], &[(0x61, 0x63)]));
        assert!(ranges_intersect(&[(0x0000, 0x00FF)], &[(0x61, 0x63)]));
        assert!(ranges_intersect(&[(0x63, 0x70)], &[(0x61, 0x63)]));
    }
}
