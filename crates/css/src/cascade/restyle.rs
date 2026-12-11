//! Incremental restyle: re-resolve only the subtrees a DOM edit can affect.
//!
//! A DOM mutation is translated into [`RestyleDamage`] through the selector
//! [`InvalidationMap`](super::InvalidationMap): a changed id/class/attribute only matters to
//! elements reachable from it through the structure of some indexed selector (itself, its
//! descendants, its later siblings or its ancestors via `:has()`). [`restyle_document`] then
//! resolves those dirty roots in document order against the previous style map, keeping every
//! untouched element's style instead of walking the whole document.
//!
//! The result is defined to be *observationally identical* to a cold resolution: the tests
//! compare the incremental map against a fresh full pass after each edit.

use super::*;
use std::collections::HashSet;

/// Bit set of restyle scopes a dirty element asks the driver to re-resolve.
///
/// Directions are relative to the element that changed, mirroring
/// [`Directions`](super::Directions): [`Self::SELF`] restyles the element,
/// [`Self::DESCENDANTS`] its subtree, [`Self::LATER_SIBLINGS`] every following sibling
/// subtree, [`Self::ANCESTORS`] the ancestors whose own style may flip because of `:has()`,
/// and [`Self::PREV_SIBLINGS`] previous sibling subtrees (`:has(+ x)`). `PREV_SIBLINGS` is
/// always handled conservatively with a full restyle.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RestyleHint(u8);

#[allow(dead_code)] // The full hint vocabulary is the public contract of the type.
impl RestyleHint {
    /// The changed element itself.
    pub const SELF: Self = Self(1);
    /// The changed element and its descendants.
    pub const DESCENDANTS: Self = Self(2);
    /// Every following sibling subtree.
    pub const LATER_SIBLINGS: Self = Self(4);
    /// Ancestors whose style may change through `:has()`.
    pub const ANCESTORS: Self = Self(8);
    /// Previous sibling subtrees (`:has(+ x)`): drives the conservative fallback.
    pub const PREV_SIBLINGS: Self = Self(16);

    const fn union(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }

    const fn intersect(self, other: Self) -> Self {
        Self(self.0 & other.0)
    }

    const fn contains(self, other: Self) -> bool {
        self.0 & other.0 == other.0
    }

    const fn is_empty(self) -> bool {
        self.0 == 0
    }
}

/// Accumulated dirty roots produced by DOM edits since the previous style pass.
///
/// Every entry is a *superset* of the elements whose style may have changed: extra roots
/// only cost work, a missing root would leave stale styles behind.
#[derive(Clone, Debug, Default)]
pub struct RestyleDamage {
    entries: Vec<(NodeId, RestyleHint)>,
    removed: Vec<NodeId>,
}

impl RestyleDamage {
    /// Records that an attribute of `element` changed from `old` to `new`.
    ///
    /// The attribute name, and the old/new values when the name is `id` or `class`, are
    /// looked up in the collection's invalidation map. A stale map or a `PREV_SIBLINGS`
    /// direction widens the damage to a conservative full restyle.
    pub fn attribute_changed(
        &mut self,
        collection: &StyleCollection,
        element: NodeId,
        name: &str,
        old: Option<&str>,
        new: Option<&str>,
    ) {
        let Some(map) = collection.invalidation_map() else {
            self.entries.push((element, RestyleHint::PREV_SIBLINGS));
            return;
        };
        let mut directions = map.for_attribute(name);
        if name.eq_ignore_ascii_case("id") {
            for value in [old, new].into_iter().flatten() {
                directions = directions.union(map.for_id(value));
            }
        } else if name.eq_ignore_ascii_case("class") {
            for value in [old, new].into_iter().flatten() {
                directions = directions.union(map.for_classes(value.split_ascii_whitespace()));
            }
        }
        directions = directions.union(map.state_dependent);
        self.apply_directions(element, directions);
    }

    /// Records that the child list of `parent` changed (insertion, removal, reorder).
    pub fn children_changed(&mut self, _collection: &StyleCollection, parent: NodeId) {
        self.subtree(parent);
    }

    /// Records that character data inside `parent` changed (`:empty`, `:has()` text tests).
    pub fn character_data_changed(&mut self, _collection: &StyleCollection, parent: NodeId) {
        self.subtree(parent);
    }

    /// Records that `node` replaced a `<old_tag>` element with a `<new_tag>` one at
    /// the same tree position.
    ///
    /// The selector index narrows the damage to the directions rules for either tag
    /// can read (the element itself, descendants, later siblings, `:has()` ancestors);
    /// the new element is always resolved. Sibling positions are unchanged because one
    /// element replaces another, so no structural pseudo-class shifts.
    pub fn element_replaced(
        &mut self,
        collection: &StyleCollection,
        node: NodeId,
        old_tag: &str,
        new_tag: &str,
        attribute_names: &[String],
    ) {
        let Some(map) = collection.invalidation_map() else {
            self.subtree(node);
            return;
        };
        let mut directions = map.for_tag(old_tag).union(map.for_tag(new_tag));
        for name in attribute_names {
            directions = directions.union(map.for_attribute(name));
        }
        self.apply_directions(node, directions);
        self.entries.push((node, RestyleHint::SELF));
    }

    /// Marks `root` and its whole subtree for re-resolution.
    pub fn subtree(&mut self, root: NodeId) {
        self.entries
            .push((root, RestyleHint::SELF.union(RestyleHint::DESCENDANTS)));
    }

    /// Records that `node` was removed from the document.
    pub fn removed(&mut self, node: NodeId) {
        self.removed.push(node);
    }

    fn apply_directions(&mut self, element: NodeId, directions: Directions) {
        // `:has()` flips restyle the anchor's descendants/later siblings: a probe that only
        // looks at the anchor's own computed style cannot observe them, so those cases go
        // conservative. When the anchor is the selector's subject, probing the ancestor's
        // style is exact (see `probe_ancestors`).
        let unprovable_ancestor = directions.contains(Directions::ANCESTORS)
            && (directions.contains(Directions::DESCENDANTS)
                || directions.contains(Directions::LATER_SIBLINGS)
                || directions.contains(Directions::PREV_SIBLINGS));
        if unprovable_ancestor || directions.contains(Directions::PREV_SIBLINGS) {
            self.entries.push((element, RestyleHint::PREV_SIBLINGS));
            return;
        }
        if directions.contains(Directions::SELF) {
            self.entries.push((element, RestyleHint::SELF));
        }
        if directions.contains(Directions::DESCENDANTS) {
            self.entries
                .push((element, RestyleHint::SELF.union(RestyleHint::DESCENDANTS)));
        }
        if directions.contains(Directions::LATER_SIBLINGS) {
            self.entries.push((element, RestyleHint::LATER_SIBLINGS));
        }
        if directions.contains(Directions::ANCESTORS) {
            self.entries.push((element, RestyleHint::ANCESTORS));
        }
    }
}

/// What [`restyle_document`] did: elements re-resolved, of which how many really changed,
/// and how many dirty roots drove the pass.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RestyleStats {
    pub restyled: usize,
    pub changed: usize,
    pub dirty_roots: usize,
}

/// Re-resolves the dirty roots in `damage` against the previous `styles`/`pseudo_styles`.
///
/// The maps are updated in place and the returned [`RestyleStats`] reports the work done.
/// Entries in `damage` that reference nodes no longer in the document are ignored, and
/// nodes listed as removed are dropped from the maps. When the damage cannot be narrowed
/// (conservative hint, stale index, or missing ancestor styles) the whole document is
/// resolved, which is always correct.
pub fn restyle_document(
    doc: &Document,
    collection: &StyleCollection,
    styles: &mut HashMap<NodeId, crate::properties::ComputedStyle>,
    pseudo_styles: &mut PseudoStyles,
    damage: &RestyleDamage,
) -> RestyleStats {
    // Same sibling-index scope as a full pass: `:nth-*` matching must see the edited tree.
    let _sibling_scope = crate::selector::document_scope();

    for &removed in &damage.removed {
        styles.remove(&removed);
        pseudo_styles.remove(&(removed, PseudoElement::Before));
        pseudo_styles.remove(&(removed, PseudoElement::After));
    }

    let old = std::mem::take(styles);
    let old_pseudos = std::mem::take(pseudo_styles);

    let mut roots: HashMap<NodeId, RestyleHint> = HashMap::new();
    let mut probes: Vec<NodeId> = Vec::new();
    // Without a previous style pass there is nothing to preserve.
    let mut full_pass = old.is_empty();
    for &(node, hint) in &damage.entries {
        // `:has(+ x)` flips touch previous siblings, which the hint set cannot express.
        if hint.contains(RestyleHint::PREV_SIBLINGS) {
            full_pass = true;
            break;
        }
        if doc.try_node(node).is_none() {
            continue;
        }
        if hint.contains(RestyleHint::ANCESTORS) {
            probes.push(node);
        }
        if hint.contains(RestyleHint::LATER_SIBLINGS) {
            let mut sibling = doc.node(node).next_sibling;
            while let Some(sibling_id) = sibling {
                let entry = roots.entry(sibling_id).or_default();
                *entry = entry.union(RestyleHint::SELF.union(RestyleHint::DESCENDANTS));
                sibling = doc.try_node(sibling_id).and_then(|node| node.next_sibling);
            }
        }
        let local = hint.intersect(RestyleHint::SELF.union(RestyleHint::DESCENDANTS));
        if !local.is_empty() {
            let entry = roots.entry(node).or_default();
            *entry = entry.union(local);
        }
    }

    if !full_pass {
        full_pass = roots
            .keys()
            .any(|&root| !ancestors_have_styles(doc, &old, root))
            || document_element_id(doc).is_some_and(|root| !old.contains_key(&root));
    }

    if !full_pass && !probes.is_empty() {
        probe_ancestors(doc, collection, &old, &probes, &mut roots);
    }

    if full_pass {
        let (new_styles, new_pseudos) =
            resolve_document_styles_from_collection_inner_with_cache(doc, collection, true, false);
        let stats = RestyleStats {
            restyled: new_styles.len(),
            changed: new_styles
                .iter()
                .filter(|(node, style)| old.get(node) != Some(style))
                .count(),
            dirty_roots: 1,
        };
        *styles = new_styles;
        *pseudo_styles = new_pseudos;
        return stats;
    }

    let mut pass = RestylePass {
        ctx: StyleResolveCtx {
            doc,
            collection,
            check_pseudos: collection.may_have_pseudo_rules(),
            root_element: document_element_id(doc),
            shared_styles: Some(&old),
            shared_keys: None,
            use_style_cache: false,
        },
        scratch: StyleResolutionScratch {
            pseudo_styles: old_pseudos,
            ..StyleResolutionScratch::new()
        },
        old: &old,
        resolved: HashSet::with_hasher(FastBuildHasher),
        stats: RestyleStats::default(),
    };
    pass.walk_roots(&roots);
    let RestylePass {
        mut scratch, stats, ..
    } = pass;

    let mut merged = old;
    merged.extend(scratch.styles.drain());
    *styles = merged;
    scratch
        .pseudo_styles
        .retain(|(node, _), _| doc.try_node(*node).is_some());
    *pseudo_styles = scratch.pseudo_styles;
    stats
}

/// Whether every element on `node`'s ancestor chain already has a style.
///
/// A dirty root can only inherit correctly when the chain above it is resolved; otherwise
/// the driver has to fall back to a full pass.
fn ancestors_have_styles(
    doc: &Document,
    styles: &HashMap<NodeId, crate::properties::ComputedStyle>,
    node: NodeId,
) -> bool {
    doc.ancestors(node).all(|ancestor| {
        doc.try_node(ancestor)
            .and_then(|node| node.as_element())
            .is_none()
            || styles.contains_key(&ancestor)
    })
}

/// Probes the ancestors of `probes` for a style flip caused by `:has()`.
///
/// This is exact only for hints where the `:has()` anchor is the selector's subject (the
/// invalidation map then reports `ANCESTORS` without a descendant/sibling direction): the
/// anchor itself is the styled element, so resolving it alone with the previous styles
/// reveals whether its subtree needs re-resolution. Anchors that style descendants or
/// later siblings are widened to a full pass in [`RestyleDamage::apply_directions`].
fn probe_ancestors(
    doc: &Document,
    collection: &StyleCollection,
    old: &HashMap<NodeId, crate::properties::ComputedStyle>,
    probes: &[NodeId],
    roots: &mut HashMap<NodeId, RestyleHint>,
) {
    let ctx = StyleResolveCtx {
        doc,
        collection,
        check_pseudos: false,
        root_element: document_element_id(doc),
        shared_styles: Some(old),
        shared_keys: None,
        use_style_cache: false,
    };
    let mut scratch = StyleResolutionScratch::new();
    for &node in probes {
        for ancestor in doc.ancestors(node) {
            if doc
                .try_node(ancestor)
                .and_then(|node| node.as_element())
                .is_none()
            {
                continue;
            }
            scratch.styles.clear();
            resolve_single_element(ctx, ancestor, &mut scratch);
            match (old.get(&ancestor), scratch.styles.get(&ancestor)) {
                (Some(previous), Some(current)) if previous == current => {}
                (None, None) => {}
                _ => {
                    let entry = roots.entry(ancestor).or_default();
                    *entry = entry.union(RestyleHint::SELF.union(RestyleHint::DESCENDANTS));
                }
            }
        }
    }
}

/// One incremental restyle pass: resolves dirty subtrees pre-order into `scratch`.
struct RestylePass<'a> {
    ctx: StyleResolveCtx<'a>,
    scratch: StyleResolutionScratch,
    old: &'a HashMap<NodeId, crate::properties::ComputedStyle>,
    resolved: HashSet<NodeId, FastBuildHasher>,
    stats: RestyleStats,
}

impl RestylePass<'_> {
    /// Whether `node`'s freshly resolved style differs from the previous one.
    fn changed_at(&self, node: NodeId) -> bool {
        match (self.old.get(&node), self.scratch.styles.get(&node)) {
            (Some(previous), Some(current)) => previous != current,
            (None, None) => false,
            _ => true,
        }
    }

    /// Resolves one node (once per pass) and counts it.
    fn resolve_one(&mut self, node: NodeId) {
        if !self.resolved.insert(node) {
            return;
        }
        if self
            .ctx
            .doc
            .try_node(node)
            .and_then(|node| node.as_element())
            .is_none()
        {
            return;
        }
        // The node may be revisited by an edit (a removed `::before` rule, a new class):
        // stale pseudo entries must go before the fresh ones are inserted.
        self.scratch
            .pseudo_styles
            .remove(&(node, PseudoElement::Before));
        self.scratch
            .pseudo_styles
            .remove(&(node, PseudoElement::After));
        let ctx = self.ctx;
        resolve_single_element(ctx, node, &mut self.scratch);
        self.stats.restyled += 1;
        if self.changed_at(node) {
            self.stats.changed += 1;
        }
    }

    /// Resolves `root` and every descendant, in document order.
    fn resolve_subtree(&mut self, root: NodeId) {
        for node in self.ctx.doc.descendants_inclusive(root) {
            self.resolve_one(node);
        }
    }

    fn restyle_root(&mut self, root: NodeId, hint: RestyleHint) {
        if hint.contains(RestyleHint::DESCENDANTS) {
            self.resolve_subtree(root);
            return;
        }
        self.resolve_one(root);
        // Inherited properties propagate to descendants: a changed element style (even from
        // a self-only selector) forces its subtree.
        if self.changed_at(root) {
            for child in self.ctx.doc.children(root) {
                self.resolve_subtree(child);
            }
        }
    }

    fn walk_roots(&mut self, roots: &HashMap<NodeId, RestyleHint>) {
        let doc = self.ctx.doc;
        for node in doc.descendants_inclusive(doc.root()) {
            let Some(&hint) = roots.get(&node) else {
                continue;
            };
            if self.resolved.contains(&node) {
                continue;
            }
            self.stats.dirty_roots += 1;
            self.restyle_root(node, hint);
        }
    }
}

#[cfg(test)]
#[path = "restyle_tests.rs"]
mod tests;
