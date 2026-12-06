//! Read-only on-demand style overlay over a committed style map.
//!
//! A cascade pass resolves a whole document into one map. Some style reads are
//! not covered by that pass: an element inside a `display: none` subtree that a
//! later stage asks about, a subtree an incremental restyle skipped, or a node
//! queried between two passes. [`StyleOverlay`] answers those reads without
//! re-running the pass: it borrows the committed map as an immutable ancestor
//! prefix and resolves only the missing ancestor chain on demand into a private
//! overlay map.
//!
//! # Validity
//!
//! The overlay is **per pass / per snapshot**. It caches styles computed from
//! one `(Document, StyleCollection)` state and is invalidated (dropped) as soon
//! as that state can change: any DOM mutation, stylesheet edit, media change or
//! new cascade pass. Never reuse it across mutations; create a fresh one over
//! the new committed map instead. The committed map itself is never mutated.

#[allow(unused_imports)]
use super::*;

/// A read-only overlay that resolves missing element styles on demand.
///
/// See the [module docs](self) for the invalidation policy.
#[derive(Debug)]
pub struct StyleOverlay<'a> {
    committed: &'a HashMap<NodeId, crate::properties::ComputedStyle>,
    overlay: HashMap<NodeId, crate::properties::ComputedStyle>,
    #[cfg(test)]
    resolve_calls: usize,
}

impl<'a> StyleOverlay<'a> {
    /// Creates an overlay over `committed`.
    ///
    /// `committed` must be current for the document and collection later passed
    /// to [`Self::style_of`]; it is borrowed read-only and never modified.
    pub fn new(committed: &'a HashMap<NodeId, crate::properties::ComputedStyle>) -> Self {
        Self {
            committed,
            overlay: HashMap::new(),
            #[cfg(test)]
            resolve_calls: 0,
        }
    }

    /// Number of styles resolved on demand and cached so far.
    pub fn overlay_len(&self) -> usize {
        self.overlay.len()
    }

    /// Whether `node`'s style was computed on demand instead of read from the
    /// committed map.
    pub fn is_cached(&self, node: NodeId) -> bool {
        self.overlay.contains_key(&node)
    }

    /// Test-only: how many times an unresolved chain was resolved.
    #[cfg(test)]
    fn resolve_calls(&self) -> usize {
        self.resolve_calls
    }

    /// Returns the style of `node`, resolving it on demand if the committed map
    /// has no entry.
    ///
    /// The result is identical to a cold full resolve for the same document and
    /// collection. Non-element nodes have no computed style and return `None`.
    /// Computed styles are cached in the overlay, so repeated queries for the
    /// same node or its ancestors do not cascade again.
    pub fn style_of(
        &mut self,
        doc: &Document,
        collection: &StyleCollection,
        node: NodeId,
    ) -> Option<&crate::properties::ComputedStyle> {
        doc.try_node(node)?.as_element()?;
        if !self.is_resolved(node) {
            // `:nth-*` matching needs the document-wide sibling table, exactly
            // like a full pass or a restyle pass.
            let _sibling_scope = crate::selector::document_scope();
            self.ensure_document_element(doc, collection);
            if !self.is_resolved(node) {
                self.resolve_chain(doc, collection, node);
            }
        }
        self.overlay
            .get(&node)
            .or_else(|| self.committed.get(&node))
    }

    fn is_resolved(&self, node: NodeId) -> bool {
        self.committed.contains_key(&node) || self.overlay.contains_key(&node)
    }

    /// Resolves the document element first: `rem` and `:root` depend on it, and
    /// a partial committed map may not contain it.
    fn ensure_document_element(&mut self, doc: &Document, collection: &StyleCollection) {
        let Some(root) = document_element_id(doc) else {
            return;
        };
        if !self.is_resolved(root) {
            self.resolve_chain(doc, collection, root);
        }
    }

    /// Resolves `node` and every unresolved element ancestor, top-down.
    ///
    /// The nearest resolved ancestor is seeded as the inheritance context and
    /// the chain is then resolved in document order, mirroring a cold pass.
    fn resolve_chain(&mut self, doc: &Document, collection: &StyleCollection, node: NodeId) {
        let mut chain = Vec::new();
        let mut current = Some(node);
        while let Some(id) = current {
            if self.is_resolved(id) {
                break;
            }
            if doc.try_node(id).and_then(|n| n.as_element()).is_some() {
                chain.push(id);
            }
            current = doc.try_node(id).and_then(|n| n.parent);
        }
        let Some(&top) = chain.last() else {
            return;
        };
        #[cfg(test)]
        {
            self.resolve_calls += 1;
        }

        let root_element = document_element_id(doc);
        let mut scratch = StyleResolutionScratch::new();
        // Seed the parent of the topmost unresolved element: `resolve_single_element`
        // looks inheritance up in the scratch map first, then in `shared_styles`.
        if let Some(parent) = doc.try_node(top).and_then(|n| n.parent)
            && let Some(style) = self
                .overlay
                .get(&parent)
                .or_else(|| self.committed.get(&parent))
        {
            scratch.styles.insert(parent, style.clone());
        }
        // `rem` resolves against the document element, which may live in the
        // overlay rather than in the committed map.
        if let Some(root) = root_element
            && !scratch.styles.contains_key(&root)
            && let Some(style) = self
                .overlay
                .get(&root)
                .or_else(|| self.committed.get(&root))
        {
            scratch.styles.insert(root, style.clone());
        }

        let ctx = StyleResolveCtx {
            doc,
            collection,
            // Pseudo styles are not exposed by the overlay.
            check_pseudos: false,
            root_element,
            shared_styles: Some(self.committed),
            shared_keys: None,
            // Same reason as restyle: the overlay mixes committed and freshly
            // resolved inheritance contexts, so the per-pass style cache could
            // alias styles computed against different ancestors.
            use_style_cache: false,
        };
        for &id in chain.iter().rev() {
            resolve_single_element(ctx, id, &mut scratch);
        }
        for id in chain {
            if let Some(style) = scratch.styles.remove(&id) {
                self.overlay.insert(id, style);
            }
        }
    }
}

#[cfg(test)]
#[path = "overlay_tests.rs"]
mod tests;
