//! Content-and-attribute signature of the stylesheet-producing elements.
//!
//! Split out of `imports.rs` (AGENTS.md §4: 500-line hard cap) because the post-script
//! reuse decision is a separate concern from loading `@import`s: the signature answers
//! "did scripting touch a `<style>`, `<link>` or `<base>`?" and nothing else.

use megi_core::Document;

/// Computes a content-and-attribute signature of stylesheet-producing elements (`<base>`,
/// `<style>`, and `<link>`).
///
/// The post-script style pass can reuse the pre-script collection only when scripts did
/// not add, remove, reorder, or mutate any `<style>`, `<link>`, or `<base>` element,
/// including `<style>` text content and `<link>`/`<base>` attributes (#462).
pub(crate) fn stylesheet_signature(document: &Document) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    let mix = |hash: &mut u64, bytes: &[u8]| {
        for &byte in bytes {
            *hash ^= u64::from(byte);
            *hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
        }
        // Record delimiter so adjacent fields cannot collide.
        *hash ^= 0xff;
        *hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    };

    for node_id in document.descendants(document.root()) {
        let Some(element) = document.node(node_id).as_element() else {
            continue;
        };
        if element.namespace != megi_core::Namespace::Html {
            continue;
        }
        let local = element.local_name.as_str();
        if local.eq_ignore_ascii_case("base") {
            mix(&mut hash, b"B");
            if let Some(href) = element.get_attribute("href") {
                mix(&mut hash, href.as_bytes());
            }
        } else if local.eq_ignore_ascii_case("style") {
            mix(&mut hash, b"S");
            for attr_name in ["media", "type", "disabled", "nonce"] {
                if let Some(val) = element.get_attribute(attr_name) {
                    mix(&mut hash, attr_name.as_bytes());
                    mix(&mut hash, val.as_bytes());
                }
            }
            for desc_id in document.descendants(node_id) {
                if let megi_core::NodeKind::Text(text) = &document.node(desc_id).kind {
                    mix(&mut hash, String::from_utf16_lossy(text).as_bytes());
                }
            }
        } else if local.eq_ignore_ascii_case("link") {
            mix(&mut hash, b"L");
            for attr_name in [
                "rel",
                "href",
                "media",
                "type",
                "disabled",
                "crossorigin",
                "integrity",
            ] {
                if let Some(val) = element.get_attribute(attr_name) {
                    mix(&mut hash, attr_name.as_bytes());
                    mix(&mut hash, val.as_bytes());
                }
            }
        }
    }
    for sheet in document.adopted_style_sheets() {
        mix(&mut hash, b"A");
        mix(&mut hash, sheet.css_text().as_bytes());
        mix(&mut hash, sheet.media().as_bytes());
        mix(&mut hash, &[u8::from(sheet.disabled())]);
    }
    hash
}
