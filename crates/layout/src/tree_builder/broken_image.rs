//! Layout of failed images (WHATWG HTML §4.8.4.3, "updating the image data").
//!
//! A browser renders an `<img>` it could not fetch, decode or allow as a *broken
//! image*: an ordinary inline box containing its `alt` text, never a replaced
//! element with the guessed 300×150 default box. The render stage marks the failure
//! with [`megi_layout::BROKEN_IMAGE_SIZE`] in the replaced-size map; deferred or
//! capped images have no entry and keep their placeholder (they are not failures).

use std::collections::HashMap;

use megi_core::{Node, NodeId};

/// True when `node_id` is an `<img>` whose data failed to load.
pub(super) fn is_broken_image(
    node_id: NodeId,
    tag: &str,
    replaced_sizes: Option<&HashMap<NodeId, (f32, f32)>>,
) -> bool {
    tag == "img"
        && replaced_sizes
            .and_then(|sizes| sizes.get(&node_id))
            .is_some_and(|&size| size == crate::BROKEN_IMAGE_SIZE)
}

/// Text content of a broken image, replacing the 16 px icon Chrome paints before
/// the alt text with an em space (paint has no glyph for the icon). An explicit
/// `alt=""` renders nothing; a missing `alt` still reserves the icon.
pub(super) fn broken_image_label(node: &Node) -> String {
    match node
        .as_element()
        .and_then(|element| element.get_attribute("alt"))
    {
        Some(alt) if !alt.trim().is_empty() => format!("\u{2003}{}", alt.trim()),
        Some(_) => String::new(),
        None => "\u{2003}".to_owned(),
    }
}
