//! Which codepoints a page can actually draw (CSS Fonts 4 §4.5).
//!
//! `@font-face` subsets declare the range they cover; asking the document which codepoints it
//! contains lets the loader drop the subsets it could never use instead of downloading them.

use megi_core::{Document, NodeId};

/// Upper bound on the codepoints tracked per document, so a giant page stays linear.
const MAX_CODEPOINTS: usize = 65_536;

/// Codepoints the document can actually draw with, as inclusive intervals.
///
/// An empty vector means "no text at all", which disables filtering rather than dropping
/// every subset.
pub(super) fn used_codepoint_ranges(document: &Document) -> Vec<(u32, u32)> {
    let mut seen = std::collections::BTreeSet::new();
    for id in document.descendants(document.root()) {
        // Only text nodes carry drawn glyphs; reading the node directly avoids building a
        // concatenated `String` (and walking the subtree again) for every element.
        let Some(text) = document.node(id).as_text() else {
            continue;
        };
        for ch in text.chars() {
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

/// The `(family, weight)` pairs the document's computed styles actually ask for.
///
/// CSS Fonts 4 §5.1: a face is only fetched when some element selects it. Collecting the
/// computed family and weight lets the loader drop the other weights of a web font, which is
/// where the megabytes go on sites that ship five weights to use two.
pub(super) fn used_face_keys(
    styles: &std::collections::HashMap<NodeId, megi_css::ComputedStyle>,
) -> Vec<(String, u16, bool)> {
    let mut keys: Vec<(String, u16, bool)> = Vec::new();
    for style in styles.values() {
        let family = style.font_family.trim().to_ascii_lowercase();
        if family.is_empty() {
            continue;
        }
        let italic = !matches!(style.font_style, megi_css::properties::FontStyle::Normal);
        let key = (family, style.font_weight, italic);
        if !keys.contains(&key) {
            keys.push(key);
        }
    }
    keys
}

/// Whether any used `(family, weight)` pair selects this face.
///
/// The family list in `font-family` may name several families, so each comma-separated name is
/// tested. A face whose weight is not listed still counts when an element asks for the family
/// without a weight the sheet declares, which keeps variable-ish setups working.
pub(super) fn face_is_used(
    family: &str,
    weight: &str,
    style: &str,
    used: &[(String, u16, bool)],
) -> bool {
    let Some((min, max)) = weight_bounds(weight) else {
        return true;
    };
    // A face with `font-style: normal` can still render italic text (synthesised), and the
    // reverse needs the real face, so only an oblique/italic face nobody selected is dropped.
    let face_italic = is_italic(style);
    let family = family.trim().to_ascii_lowercase();
    used.iter().any(|(used_family, used_weight, used_italic)| {
        (min..=max).contains(used_weight)
            && (!face_italic || *used_italic)
            && used_family
                .split(',')
                .any(|name| name.trim().trim_matches('"').trim_matches('\'') == family)
    })
}

/// Inclusive weight range a face declares, accepting the `100 900` form of a variable font.
fn weight_bounds(weight: &str) -> Option<(u16, u16)> {
    let mut parts = weight.split_whitespace();
    let first = parts.next()?.parse::<u16>().ok()?;
    match parts.next() {
        Some(second) => {
            let second = second.parse::<u16>().ok()?;
            Some((first.min(second), first.max(second)))
        }
        None => Some((first, first)),
    }
}

fn is_italic(style: &str) -> bool {
    style.trim().eq_ignore_ascii_case("italic") || style.trim().eq_ignore_ascii_case("oblique")
}

/// Faces the page can actually paint with, and how many were dropped.
///
/// CSS Fonts 4 §4.5 skips a face whose `unicode-range` cannot supply a codepoint the page
/// uses, and a face whose weight no element selects is never downloaded either. Callers must
/// plan the fetch after this filter, not before: the transfer batches faces, so planning a
/// dropped face makes a wave wait for a file nobody will paint with.
pub(super) fn usable_faces(
    faces: &[super::webfonts_fetch::LocatedFontFace],
    used: Option<&[(u32, u32)]>,
    used_faces: &[(String, u16, bool)],
    retain_by_use: bool,
) -> (Vec<super::webfonts_fetch::LocatedFontFace>, usize) {
    let mut usable = Vec::with_capacity(faces.len());
    let mut skipped = 0usize;
    for (base_url, face) in faces {
        let out_of_range = used.is_some_and(|used| {
            !used.is_empty()
                && !face.unicode_ranges.is_empty()
                && !ranges_intersect(&face.unicode_ranges, used)
        });
        if out_of_range
            || (retain_by_use && !face_is_used(&face.family, &face.weight, &face.style, used_faces))
        {
            skipped += 1;
            continue;
        }
        usable.push((base_url.clone(), face.clone()));
    }
    (usable, skipped)
}

/// Whether the style filter applies at all.
///
/// A page whose faces are all unreferenced (styled by script later, say) keeps its full set
/// rather than none.
pub(super) fn retains_by_use(
    faces: &[super::webfonts_fetch::LocatedFontFace],
    used_faces: &[(String, u16, bool)],
) -> bool {
    !used_faces.is_empty()
        && faces
            .iter()
            .any(|(_, face)| face_is_used(&face.family, &face.weight, &face.style, used_faces))
}

#[cfg(test)]
mod tests {
    use super::{face_is_used, usable_faces};
    use super::{ranges_intersect, used_codepoint_ranges};

    fn face(
        family: &str,
        weight: &str,
        ranges: Vec<(u32, u32)>,
    ) -> crate::webfonts_fetch::LocatedFontFace {
        let url = megi_net::url::Url::parse("https://example.test/f.woff2").expect("url");
        let rule = megi_css::rule::FontFaceRule {
            family: family.to_string(),
            sources: Vec::new(),
            weight: weight.to_string(),
            style: "normal".to_string(),
            unicode_ranges: ranges,
        };
        (url, rule)
    }

    // A dropped face must not reach the planner: the fetch batches faces, so planning a
    // subset no element can paint with makes a wave wait for it (tokio.rs: 3 s for 2 KB).
    #[test]
    fn usable_faces_drops_out_of_range_and_unselected_weights() {
        let faces = vec![
            face("Inter", "400", vec![(0x0, 0xFF)]),
            face("Inter", "400", vec![(0x400, 0x4FF)]),
            face("Inter", "700", vec![(0x0, 0xFF)]),
        ];
        let used = [('a' as u32, 'z' as u32)];
        let used_faces = vec![("inter".to_string(), 400u16, false)];
        let (usable, skipped) = usable_faces(&faces, Some(&used), &used_faces, true);
        assert_eq!(
            skipped, 2,
            "the cyrillic subset and the unused weight are dropped"
        );
        assert_eq!(usable.len(), 1);
        assert_eq!(usable[0].1.weight, "400");
        assert!(face_is_used("Inter", "400", "normal", &used_faces));
    }

    use megi_core::{Document, Namespace};

    #[test]
    fn a_variable_weight_range_covers_the_weights_the_page_uses() {
        let used = vec![("inter".to_string(), 650u16, false)];
        assert!(
            face_is_used("Inter", "100 900", "normal", &used),
            "a variable face covers every weight in its range"
        );
        assert!(!face_is_used("Inter", "700 800", "normal", &used));
    }

    // An italic face nobody selected is never downloaded; the upright face still covers the
    // family because the browser synthesises oblique text from it.
    #[test]
    fn an_unselected_italic_face_is_dropped_but_the_upright_one_stays() {
        let upright_only = vec![("ibm plex mono".to_string(), 400u16, false)];
        assert!(!face_is_used(
            "IBM Plex Mono",
            "400",
            "italic",
            &upright_only
        ));
        assert!(face_is_used(
            "IBM Plex Mono",
            "400",
            "normal",
            &upright_only
        ));
        let with_italic = vec![("ibm plex mono".to_string(), 400u16, true)];
        assert!(face_is_used("IBM Plex Mono", "400", "italic", &with_italic));
    }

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
