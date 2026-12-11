//! Temporal CSS style mutation: animation and transition application.
//!
//! Sized submodule of the `cascade` facade: the public functions are re-exported
//! by the parent, while the implementation stays behind that narrow interface.

#[allow(unused_imports)]
use super::*;

/// Applies embedded CSS animations to already-resolved computed styles at `time_ms`.
///
/// The base styles are used as the underlying values; animated styles are not
/// re-inherited into descendants in this pass (animating an inherited property such as
/// `font-size` affects the element's own box but not its children's inherited value).
/// Callers that need live animation advance `time_ms` and re-run the pass.
pub fn apply_animations_to_styles(
    doc: &Document,
    styles: &mut HashMap<NodeId, crate::properties::ComputedStyle>,
    collection: &StyleCollection,
    time_ms: f32,
) {
    if collection.keyframes.is_empty() || !time_ms.is_finite() {
        return;
    }
    let mut animated: Vec<(NodeId, crate::properties::ComputedStyle)> = Vec::new();
    for node_id in doc.descendants(doc.root()) {
        let Some(base) = styles.get(&node_id) else {
            continue;
        };
        if base.animations.is_empty() {
            continue;
        }
        let style = crate::animation_runtime::apply_animations(
            base,
            &base.animations,
            &collection.keyframes,
            time_ms,
        );
        animated.push((node_id, style));
    }
    let animated_roots: Vec<NodeId> = animated.iter().map(|(node, _)| *node).collect();
    for (node_id, style) in animated {
        styles.insert(node_id, style);
    }
    // CSS Animations 1 §5: an animated inherited property changes the value its
    // descendants inherit. Re-resolve those descendants' inherited fields unless
    // they have a winning declaration of their own (#2331).
    reinstate_inheritance(doc, styles, collection, animated_roots);
}

/// Copies the animated inherited values into the descendants of `roots`.
///
/// A descendant keeps its own value when the cascade has a winning declaration for the
/// property; inline `style=""` declarations count as well.
fn reinstate_inheritance(
    doc: &Document,
    styles: &mut HashMap<NodeId, crate::properties::ComputedStyle>,
    collection: &StyleCollection,
    roots: Vec<NodeId>,
) {
    let mut stack: Vec<NodeId> = Vec::new();
    for root in roots {
        let mut child = doc.node(root).first_child;
        while let Some(id) = child {
            stack.push(id);
            child = doc.node(id).next_sibling;
        }
    }
    while let Some(node_id) = stack.pop() {
        let mut child = doc.node(node_id).first_child;
        while let Some(id) = child {
            stack.push(id);
            child = doc.node(id).next_sibling;
        }
        let Some(parent_id) = doc.node(node_id).parent else {
            continue;
        };
        let Some(parent_style) = styles.get(&parent_id).cloned() else {
            continue;
        };
        let inline = doc
            .node(node_id)
            .as_element()
            .and_then(|element| element.get_attribute("style"))
            .map(|v| crate::parse_inline_style(&v));
        let cascaded = crate::media::with_color_scheme(parent_style.color_scheme, || {
            crate::resolve_cascaded_properties(doc, node_id, collection, inline.as_deref())
        });
        let Some(style) = styles.get_mut(&node_id) else {
            continue;
        };
        let mut changed = false;
        macro_rules! inherit {
            ($property:literal, $field:ident) => {
                if !cascaded.contains_key($property) {
                    style.$field = parent_style.$field.clone();
                    changed = true;
                }
            };
        }
        inherit!("color", color);
        inherit!("font-size", font_size);
        inherit!("font-weight", font_weight);
        inherit!("font-style", font_style);
        inherit!("font-family", font_family);
        inherit!("line-height", line_height);
        inherit!("line-height", line_height_factor);
        inherit!("text-align", text_align);
        inherit!("text-overflow", text_overflow);
        inherit!("text-transform", text_transform);
        inherit!("white-space", white_space);
        inherit!("writing-mode", writing_mode);
        inherit!("column-count", column_count);
        inherit!("word-spacing", word_spacing);
        inherit!("letter-spacing", letter_spacing);
        inherit!("visibility", visibility);
        inherit!("color-scheme", color_scheme);
        inherit!("list-style-type", list_style_type);
        inherit!("list-style-image", list_style_image);
        inherit!("direction", direction);
        inherit!("unicode-bidi", unicode_bidi);
        inherit!("text-shadow", text_shadows);
        if changed {
            style.refresh_fingerprint();
        }
    }
}

/// Applies embedded CSS animations to already-resolved pseudo-element styles at `time_ms`.
pub fn apply_animations_to_pseudo_styles(
    pseudo_styles: &mut PseudoStyles,
    collection: &StyleCollection,
    time_ms: f32,
) {
    if collection.keyframes.is_empty() || !time_ms.is_finite() || pseudo_styles.is_empty() {
        return;
    }
    for base in pseudo_styles.values_mut() {
        if base.animations.is_empty() {
            continue;
        }
        *base = crate::animation_runtime::apply_animations(
            base,
            &base.animations,
            &collection.keyframes,
            time_ms,
        );
    }
}

/// Applies CSS transitions between `from_styles` and `styles` at `elapsed_ms`.
pub fn apply_transitions_to_styles(
    doc: &Document,
    from_styles: &HashMap<NodeId, crate::properties::ComputedStyle>,
    styles: &mut HashMap<NodeId, crate::properties::ComputedStyle>,
    collection: &StyleCollection,
    elapsed_ms: f32,
) {
    if from_styles.is_empty() || !elapsed_ms.is_finite() {
        return;
    }
    let slot_lookup = previous_style_slot_lookup(doc, from_styles);
    let mut transitioned: Vec<(NodeId, crate::properties::ComputedStyle)> = Vec::new();
    for node_id in doc.descendants(doc.root()) {
        let from = match &slot_lookup {
            Some(by_slot) => by_slot.get(&node_id.slot()).copied(),
            None => from_styles.get(&node_id),
        };
        let (Some(from), Some(to)) = (from, styles.get(&node_id)) else {
            continue;
        };
        if to.transitions.is_empty() {
            continue;
        }
        let style = crate::animation_runtime::apply_transitions(from, to, elapsed_ms);
        if &style != to {
            transitioned.push((node_id, style));
        }
    }
    let transitioned_roots: Vec<NodeId> = transitioned.iter().map(|(node, _)| *node).collect();
    for (node_id, style) in transitioned {
        styles.insert(node_id, style);
    }
    // The same re-inheritance applies to transitions of inherited properties.
    reinstate_inheritance(doc, styles, collection, transitioned_roots);
}

/// Applies CSS transitions between `from_pseudos` and `pseudo_styles` at `elapsed_ms`.
pub fn apply_transitions_to_pseudo_styles(
    from_pseudos: &PseudoStyles,
    pseudo_styles: &mut PseudoStyles,
    elapsed_ms: f32,
) {
    if from_pseudos.is_empty() || pseudo_styles.is_empty() || !elapsed_ms.is_finite() {
        return;
    }
    for (key, to) in pseudo_styles.iter_mut() {
        if to.transitions.is_empty() {
            continue;
        }
        let Some(from) = from_pseudos.get(key) else {
            continue;
        };
        *to = crate::animation_runtime::apply_transitions(from, to, elapsed_ms);
    }
}
