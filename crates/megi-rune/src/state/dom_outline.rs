//! DOM outline for the DevTools Elements tab.

use std::collections::HashMap;

use megi_webview::WebFrame;

/// One element in the page's DOM outline, with the box it painted.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct DomNode {
    /// Packed DOM handle, used to match the row with the painted region.
    pub id: u32,
    /// Element nesting depth.
    pub depth: u16,
    /// Lowercase tag name, with `#id`/`.class` hints in [`Self::label`].
    pub tag: String,
    /// Short human label: id, classes or first text.
    pub label: String,
    /// Painted box in CSS pixels, when the element painted something.
    pub rect: Option<[f32; 4]>,
}

/// Walks the committed document in paint order and keeps enough to draw an Elements tree.
pub(crate) fn dom_outline(frame: &WebFrame) -> Vec<DomNode> {
    let mut rects: HashMap<u32, [f32; 4]> = HashMap::new();
    for region in &frame.hit_regions {
        let Some(id) = region.node_id else { continue };
        if region.rect.width <= 0.0 || region.rect.height <= 0.0 {
            continue;
        }
        rects.entry(id.get()).or_insert([
            region.rect.x,
            region.rect.y,
            region.rect.width,
            region.rect.height,
        ]);
    }
    let doc = &frame.document;
    let mut out = Vec::new();
    let mut stack = vec![(doc.root(), 0u16)];
    while let Some((id, depth)) = stack.pop() {
        if out.len() >= 800 {
            break;
        }
        let node = doc.node(id);
        if let Some(element) = node.as_element() {
            let tag = element.tag_name().to_ascii_lowercase();
            let mut label = element.get_attribute("id").unwrap_or_default().to_owned();
            if let Some(class) = element.get_attribute("class")
                && !class.trim().is_empty()
            {
                if !label.is_empty() {
                    label.push('.');
                }
                label.push_str(class.trim());
            }
            if label.is_empty() {
                label = doc
                    .children(id)
                    .filter_map(|child| doc.node(child).as_text())
                    .map(|v| v.trim().to_owned())
                    .find(|text| !text.is_empty())
                    .map(|text| text.chars().take(42).collect())
                    .unwrap_or_default();
            }
            out.push(DomNode {
                id: id.get(),
                depth,
                tag,
                label,
                rect: rects.get(&id.get()).copied(),
            });
        }
        let children: Vec<_> = doc.children(id).collect();
        for child in children.into_iter().rev() {
            stack.push((child, depth + 1));
        }
    }
    out
}
