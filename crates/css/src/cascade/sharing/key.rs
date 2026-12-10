//! Subject and ancestor-context hashing for style sharing.
//!
//! Sharing compares two elements on a 128-bit subject hash (namespace, local
//! name, attributes, interaction state) and, across parents, on an ancestor
//! chain hash. A subject hash collision only causes extra exact comparisons,
//! never an incorrect reuse: it is followed by an attribute-by-attribute
//! equality check. The context hash is used only for selectors that read
//! ancestor attributes/tags.

use super::*;

/// Hashes the subject inputs that style sharing compares: namespace, local name,
/// every attribute and the interaction state.
pub(super) fn subject_key(doc: &Document, node: NodeId, state: u8) -> u128 {
    fn mix(first: &mut u64, second: &mut u64, value: u64) {
        *first ^= value.wrapping_mul(0x100_0000_01b3);
        *first = (*first).rotate_left(27).wrapping_mul(0x9e37_79b9_7f4a_7c15);
        *second ^= value.wrapping_add(0x1656_67b1_9e37_79f9);
        *second = (*second)
            .rotate_left(31)
            .wrapping_mul(0x94d0_49bb_1331_11eb);
    }
    fn text(first: &mut u64, second: &mut u64, value: &str) {
        for byte in value.bytes() {
            mix(first, second, u64::from(byte) + 1);
        }
        mix(first, second, 0xff);
    }
    let Some(element) = doc.node(node).as_element() else {
        return 0;
    };
    let mut first = 0xcbf2_9ce4_8422_2325;
    let mut second = 0x9e37_79b9_7f4a_7c15;
    text(
        &mut first,
        &mut second,
        element.namespace.uri().unwrap_or(""),
    );
    text(&mut first, &mut second, &element.local_name);
    mix(
        &mut first,
        &mut second,
        u64::from(element.template_contents.is_some()),
    );
    mix(&mut first, &mut second, u64::from(state));
    mix(&mut first, &mut second, element.attributes.len() as u64);
    for attribute in &element.attributes {
        text(
            &mut first,
            &mut second,
            attribute.namespace.uri().unwrap_or(""),
        );
        text(&mut first, &mut second, &attribute.local_name);
        text(&mut first, &mut second, &attribute.value);
    }
    let high = first ^ (second >> 32);
    (u128::from(high) << 64) | u128::from(second ^ (first >> 32))
}

/// Interaction-state bits the selector engine can read without an attribute.
pub(super) fn state_mask(doc: &Document, node: NodeId) -> u8 {
    let mut mask = 0;
    if crate::state::is_focused(doc, node) {
        mask |= 1;
    }
    if crate::state::is_focus_visible(doc, node) {
        mask |= 2;
    }
    if crate::state::is_hovered(doc, node) {
        mask |= 4;
    }
    if crate::state::is_active(doc, node) {
        mask |= 8;
    }
    mask
}

/// Hashes the ancestor chain of `node` (excluding the node itself): namespace,
/// local name, attributes and interaction state of every ancestor.
///
/// `cache` stores the key of every ancestor already reached by this pass, so a
/// child only extends its parent's key instead of rehashing the whole chain.
/// Equal keys mean that every selector which only reads ancestor tags,
/// attributes, interaction state and the descendant/child relation between
/// them must match both nodes identically. Selectors with sibling combinators,
/// positional/structural pseudo-classes or `:has()`/`:empty` are excluded by
/// the caller and revalidated normally.
pub(super) fn context_key(
    doc: &Document,
    node: NodeId,
    cache: &mut HashMap<NodeId, u128, FastBuildHasher>,
) -> u128 {
    if let Some(&key) = cache.get(&node) {
        return key;
    }
    // Walk up to the nearest cached ancestor, collecting the missing links
    // bottom-up; then hash them top-down so every prefix is cached.
    let mut chain = Vec::new();
    let mut current = node;
    let mut key = 0x243f_6a88_85a3_08d3_1319_8a2e_0370_7344;
    while let Some(parent) = doc.node(current).parent {
        if let Some(&cached) = cache.get(&parent) {
            key = cached;
            break;
        }
        chain.push(parent);
        current = parent;
    }
    for &ancestor in chain.iter().rev() {
        if doc.node(ancestor).as_element().is_some() {
            let state = state_mask(doc, ancestor);
            key = mix_context(key, subject_key(doc, ancestor, state));
        } else {
            key = mix_context(key, 0xd1b5_4a32_d192_ed03_1172_c7a8_9c2d_6d9f);
        }
        cache.insert(ancestor, key);
    }
    key
}

/// Exact sibling/type position of `node`: `(index, from_end, type_index,
/// type_from_end)`, each 1-based and packed into 32 bits. Equal keys make every
/// positional pseudo-class on the subject match identically. Cached by the
/// caller so it is only computed when a subject-positional selector is compared.
pub(super) fn position_key(doc: &Document, node: NodeId) -> Option<u128> {
    let (index, from_end, type_index, type_from_end) =
        crate::selector::cached_sibling_indices(doc, node)?;
    let field = |value: usize| value.min(u32::MAX as usize) as u128;
    Some(
        field(index)
            | (field(from_end) << 32)
            | (field(type_index) << 64)
            | (field(type_from_end) << 96),
    )
}

/// Joins an ancestor chain key with one ancestor's subject key.
fn mix_context(key: u128, subject: u128) -> u128 {
    let mut low = key as u64 ^ (subject as u64).rotate_left(17);
    low = low.wrapping_mul(0x9e37_79b9_7f4a_7c15).rotate_left(29);
    let mut high = (key >> 64) as u64 ^ ((subject >> 64) as u64).rotate_left(41).wrapping_add(low);
    high = high.wrapping_mul(0x94d0_49bb_1331_11eb).rotate_left(23);
    (u128::from(high) << 64) | u128::from(low ^ high)
}
