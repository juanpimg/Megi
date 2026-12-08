//! Document construction, accessors and arena slot bookkeeping.

use crate::{
    Attribute, Document, DomError, ElementData, GENERATION_MASK, MAX_ATTRIBUTE_VALUE_BYTES,
    MAX_ATTRIBUTES_PER_ELEMENT, MAX_SLOTS, Namespace, Node, NodeId, NodeKind, QuirksMode,
    ShadowRootData, ShadowRootMode, next_arena_id, node_payload_bytes, tombstone_node,
};

impl Document {
    /// Creates a new `Document` with its root `NodeKind::Document` node at arena slot 0.
    pub fn new() -> Self {
        let arena_id = next_arena_id();
        let generation_seed = (arena_id % (GENERATION_MASK as u64)) as u32;
        let root_id = NodeId::pack(0, generation_seed);
        let root_node = Node {
            id: root_id,
            generation: 0,
            parent: None,
            first_child: None,
            last_child: None,
            prev_sibling: None,
            next_sibling: None,
            kind: NodeKind::Document,
        };
        Self {
            nodes: vec![root_node],
            generations: vec![0],
            occupied: vec![true],
            free_list: Vec::new(),
            live: 1,
            root: root_id,
            arena_id,
            generation_seed,
            adopted_style_sheets: Vec::new(),
            defined_custom_elements: std::collections::BTreeSet::new(),
            shadow_roots: std::collections::HashMap::new(),
            manual_slot_assignment: std::collections::HashMap::new(),
            quirks_mode: QuirksMode::NoQuirks,
        }
    }

    /// Attaches a shadow root to `host` and returns the root `DocumentFragment`
    /// (WHATWG DOM §4.8.2: `attachShadow`).
    ///
    /// The shadow tree is separate from the host's light children. A host has at
    /// most one shadow root; the error is a hierarchy request naming the existing
    /// root. The root is a plain `DocumentFragment` node, like the spec's
    /// ShadowRoot (which inherits from DocumentFragment, nodeType 11).
    pub fn attach_shadow(
        &mut self,
        host: NodeId,
        mode: ShadowRootMode,
    ) -> Result<NodeId, DomError> {
        if self.slot_of(host).is_none() {
            return Err(DomError::UnknownNode(host));
        }
        if self.node(host).as_element().is_none() {
            return Err(DomError::NotAnElement(host));
        }
        if let Some(existing) = self.shadow_roots.get(&host) {
            return Err(DomError::HierarchyRequest {
                parent: host,
                child: existing.root,
            });
        }
        let root = self.create_node(NodeKind::DocumentFragment);
        self.shadow_roots
            .insert(host, ShadowRootData { root, mode });
        Ok(root)
    }

    /// The shadow root attached to `host`, whatever its mode.
    pub fn shadow_root(&self, host: NodeId) -> Option<NodeId> {
        self.shadow_roots.get(&host).map(|data| data.root)
    }

    /// Shadow root metadata (root handle and mode) for `host`.
    pub fn shadow_root_data(&self, host: NodeId) -> Option<ShadowRootData> {
        self.shadow_roots.get(&host).copied()
    }

    /// The host element that owns the shadow root `root`.
    pub fn shadow_host(&self, root: NodeId) -> Option<NodeId> {
        self.shadow_roots
            .iter()
            .find(|(_, data)| data.root == root)
            .map(|(host, _)| *host)
    }

    /// Name of a `<slot>` element (`name` attribute; empty when unnamed).
    ///
    /// Returns `None` when `slot` is not an HTML `<slot>`.
    pub fn slot_name(&self, slot: NodeId) -> Option<String> {
        let element = self.try_node(slot)?.as_element()?;
        if element.namespace != Namespace::Html || !element.local_name.eq_ignore_ascii_case("slot")
        {
            return None;
        }
        Some(element.get_attribute("name").unwrap_or_default().to_owned())
    }

    /// Root of the tree containing `node` (the document root or a shadow root).
    pub fn tree_root(&self, node: NodeId) -> Option<NodeId> {
        let mut current = node;
        loop {
            match self.try_node(current)?.parent {
                Some(parent) => current = parent,
                None => return Some(current),
            }
        }
    }

    /// First `<slot>` in `root`'s tree with the given name (WHATWG DOM §4.8.4).
    fn first_slot_named(&self, root: NodeId, name: &str) -> Option<NodeId> {
        self.descendants(root)
            .find(|&node| self.slot_name(node).as_deref() == Some(name))
    }

    /// Slot name requested by a slotable node (element or text) through `slot`.
    fn slotable_requested_name(&self, node: NodeId) -> Option<String> {
        match &self.try_node(node)?.kind {
            NodeKind::Element(element) => {
                Some(element.get_attribute("slot").unwrap_or_default().to_owned())
            }
            NodeKind::Text(_) => Some(String::new()),
            _ => None,
        }
    }

    /// Drops the shadow root registry, e.g. after the trees were materialized
    /// into the light tree by a rendering pass.
    pub fn clear_shadow_roots(&mut self) {
        self.shadow_roots.clear();
    }

    /// Whether any element in this document hosts a shadow root.
    ///
    /// Callers use it to keep shadow-unaware fast paths when there is nothing
    /// to compose.
    pub fn has_shadow_roots(&self) -> bool {
        !self.shadow_roots.is_empty()
    }

    /// Children of `node` in the flattened tree (WHATWG DOM §4.8.6):
    /// a host element shows its shadow tree, and a `<slot>` in a shadow tree
    /// shows its assigned nodes (or its fallback children when none).
    pub fn composed_children(&self, node: NodeId) -> Vec<NodeId> {
        // One level only: a host shows the shadow root's children (slots
        // included), and a slot shows its assigned nodes. Callers recurse by
        // asking each returned child for its own composed children.
        if let Some(root) = self.shadow_root(node) {
            return self.children(root).collect();
        }
        if self.slot_name(node).is_some()
            && self
                .tree_root(node)
                .and_then(|root| self.shadow_host(root))
                .is_some()
        {
            let assigned = self.assigned_nodes(node);
            if !assigned.is_empty() {
                return assigned;
            }
        }
        self.children(node).collect()
    }

    /// WHATWG DOM §4.8.4: manually assigns `nodes` to `slot` (`slot.assign`).
    ///
    /// An empty list restores automatic distribution.
    pub fn assign_slot(&mut self, slot: NodeId, nodes: Vec<NodeId>) -> Result<(), DomError> {
        if self.slot_name(slot).is_none() {
            return Err(DomError::NotAnElement(slot));
        }
        if nodes.is_empty() {
            self.manual_slot_assignment.remove(&slot);
        } else {
            self.manual_slot_assignment.insert(slot, nodes);
        }
        Ok(())
    }

    /// Nodes manually assigned to `slot` (empty when distribution is automatic).
    pub fn manual_slot_nodes(&self, slot: NodeId) -> &[NodeId] {
        self.manual_slot_assignment
            .get(&slot)
            .map(Vec::as_slice)
            .unwrap_or_default()
    }

    /// First slot in `root`'s tree whose manual assignment claims `node`.
    fn manual_slot_owner(&self, root: NodeId, node: NodeId) -> Option<NodeId> {
        self.descendants(root)
            .filter(|&candidate| self.slot_name(candidate).is_some())
            .find(|&candidate| self.manual_slot_nodes(candidate).contains(&node))
    }

    /// Whether any slot claims `node` manually (it then leaves the auto pool).
    fn is_manually_assigned(&self, node: NodeId) -> bool {
        self.manual_slot_assignment
            .values()
            .any(|nodes| nodes.contains(&node))
    }

    /// WHATWG DOM §4.8.4: nodes assigned to `slot`.
    ///
    /// Manual assignment wins; automatic distribution only fills what is left,
    /// and only the first slot with a given name is active.
    pub fn assigned_nodes(&self, slot: NodeId) -> Vec<NodeId> {
        let Some(name) = self.slot_name(slot) else {
            return Vec::new();
        };
        let Some(root) = self.tree_root(slot) else {
            return Vec::new();
        };
        let Some(host) = self.shadow_host(root) else {
            return Vec::new();
        };
        let mut assigned: Vec<NodeId> = self
            .manual_slot_nodes(slot)
            .iter()
            .copied()
            .filter(|&node| self.manual_slot_owner(root, node) == Some(slot))
            .collect();
        if self.first_slot_named(root, &name) == Some(slot) {
            let automatic: Vec<NodeId> = self
                .children(host)
                .filter(|&child| {
                    self.slotable_requested_name(child).as_deref() == Some(name.as_str())
                        && !self.is_manually_assigned(child)
                        && !assigned.contains(&child)
                })
                .collect();
            assigned.extend(automatic);
        }
        assigned
    }

    /// Whether `ancestor` is `node` or one of its ancestors in shadow-including
    /// tree order, crossing from a shadow root to its host (WHATWG DOM §2.9).
    pub fn is_shadow_including_inclusive_ancestor(&self, ancestor: NodeId, node: NodeId) -> bool {
        let mut current = Some(node);
        // Hosts and roots come from separate maps; the guard stops a malformed
        // host-in-its-own-shadow-tree cycle.
        for _ in 0..4096 {
            let Some(candidate) = current else {
                return false;
            };
            if candidate == ancestor {
                return true;
            }
            let Some(data) = self.try_node(candidate) else {
                return false;
            };
            current = match data.parent {
                Some(parent) => Some(parent),
                None => self.shadow_host(candidate),
            };
        }
        false
    }

    /// WHATWG DOM §2.9 retargeting algorithm: the `target` an observer at
    /// `relative_to` sees, crossing shadow boundaries up to their hosts.
    pub fn retarget(&self, relative_to: NodeId, target: NodeId) -> NodeId {
        let mut current = target;
        loop {
            let Some(root) = self.tree_root(current) else {
                return current;
            };
            let Some(host) = self.shadow_host(root) else {
                return current;
            };
            if self.is_shadow_including_inclusive_ancestor(root, relative_to) {
                return current;
            }
            current = host;
        }
    }

    /// WHATWG DOM §4.8.5: slot that `node` is assigned to, if any.
    ///
    /// `assignedSlot` hides slots of closed shadow roots, like the web.
    pub fn assigned_slot(&self, node: NodeId) -> Option<NodeId> {
        let name = self.slotable_requested_name(node)?;
        let host = self.try_node(node)?.parent?;
        let data = self.shadow_root_data(host)?;
        // Manual assignment wins over the slot-name distribution.
        let slot = self
            .manual_slot_owner(data.root, node)
            .or_else(|| self.first_slot_named(data.root, &name))?;
        if data.mode == ShadowRootMode::Closed {
            return None;
        }
        Some(slot)
    }

    /// Constructed stylesheets adopted by this document (CSSOM §3.1), in cascade order.
    ///
    /// The document keeps the adopted list: consumers get an owned snapshot, so
    /// scripts may re-adopt sheets while a renderer walks the copy it took, and
    /// no caller can hold a reference into a list the document replaces whole.
    #[must_use]
    pub fn adopted_style_sheets(&self) -> Vec<crate::AdoptedStyleSheet> {
        self.adopted_style_sheets.clone()
    }

    /// Replaces the adopted sheets; order is author-origin cascade order.
    ///
    /// The list stays the document's: it is refilled in place, so re-adopting
    /// the same array from script does not churn the document's allocation.
    pub fn set_adopted_style_sheets(&mut self, sheets: Vec<crate::AdoptedStyleSheet>) {
        self.adopted_style_sheets.clear();
        self.adopted_style_sheets.extend(sheets);
    }

    /// Records that the custom element named `local_name` now has a definition.
    ///
    /// WHATWG HTML §4.13.5: an element is *defined* once a definition for its name
    /// exists in the document's `CustomElementRegistry`. The registry lives in the JS
    /// realm, which the style engine never sees, so every successful
    /// `customElements.define()` mirrors the registered name here; `:defined`
    /// (Selectors Level 4 §5.4) answers from this set. Re-defining a name is a no-op
    /// here (the spec rejects duplicate registrations before this point).
    pub fn define_custom_element(&mut self, local_name: &str) {
        if !local_name.is_empty() {
            self.defined_custom_elements.insert(local_name.to_owned());
        }
    }

    /// Whether `local_name` has a custom element definition (WHATWG HTML §4.13.5).
    ///
    /// Built-in element names are never recorded here: they are always defined, and
    /// [`crate::Document`] callers combine this answer with the namespace/local-name
    /// rule of Selectors Level 4 §5.4.
    #[must_use]
    pub fn is_custom_element_defined(&self, local_name: &str) -> bool {
        self.defined_custom_elements.contains(local_name)
    }

    /// The registered custom element names, in sorted order.
    ///
    /// Style caches key their validity on a signature of the document's style inputs; the
    /// set of defined names is one of them (`:defined` reads it), and a definition changes
    /// no node, so consumers that hash the tree must hash this list too.
    pub fn defined_custom_element_names(&self) -> impl Iterator<Item = &str> + '_ {
        self.defined_custom_elements.iter().map(String::as_str)
    }

    /// Returns the root `Document` node's [`NodeId`].
    #[inline]
    pub const fn root(&self) -> NodeId {
        self.root
    }

    /// Returns the number of **live** nodes in the arena (including the root node).
    ///
    /// After removals this can be smaller than [`Document::allocated`]; the difference is
    /// the number of reusable slots ([`Document::free_slots`]). The HTML parser never
    /// removes nodes, so for parsed documents `len() == allocated()`.
    #[inline]
    pub fn len(&self) -> usize {
        self.live
    }

    /// Returns `true` if the arena has no live nodes (never true for a valid `Document`,
    /// whose root node is always live).
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.live == 0
    }

    /// Returns the number of arena slots ever allocated (live + reusable free slots).
    ///
    /// This is the capacity high-water mark of the arena, not the live node count.
    #[inline]
    pub fn allocated(&self) -> usize {
        self.nodes.len()
    }

    /// Returns the number of freed slots currently available for reuse.
    #[inline]
    pub fn free_slots(&self) -> usize {
        self.free_list.len()
    }

    /// Returns a rough estimate of the memory owned by this document, in bytes.
    ///
    /// It sums the arena arrays (at their capacity) plus heap payloads (`String`s and
    /// attribute storage) of live nodes. The estimate is intentionally approximate: it is
    /// meant for anti-DoS budgets and diagnostics, not allocator accounting.
    pub fn estimate_bytes(&self) -> usize {
        let mut total = std::mem::size_of::<Self>()
            + self.nodes.capacity() * std::mem::size_of::<Node>()
            + self.generations.capacity() * std::mem::size_of::<u32>()
            + self.occupied.capacity() * std::mem::size_of::<bool>()
            + self.free_list.capacity() * std::mem::size_of::<u32>()
            + self.adopted_style_sheets.capacity()
                * std::mem::size_of::<crate::AdoptedStyleSheet>()
            + self
                .adopted_style_sheets
                .iter()
                .map(crate::AdoptedStyleSheet::estimate_bytes)
                .sum::<usize>()
            + self
                .defined_custom_elements
                .iter()
                .map(|name| name.capacity() + std::mem::size_of::<String>())
                .sum::<usize>();
        for (slot, node) in self.nodes.iter().enumerate() {
            if self.occupied[slot] {
                total += node_payload_bytes(node);
            }
        }
        total
    }

    /// Returns the process-unique identity of this document's arena.
    ///
    /// Handles are only meaningful for the arena that created them; this id can be logged
    /// to debug cross-document handle mix-ups.
    pub const fn arena_id(&self) -> u64 {
        self.arena_id
    }

    /// Returns `true` when `id` addresses a **live** node of this document.
    ///
    /// This is the non-panicking identity check: it is `false` for out-of-range handles,
    /// for stale handles whose slot was freed (or freed and reused), and for handles from
    /// another [`Document`] (detected through the per-arena generation seed; exact except
    /// for arenas whose ids are congruent modulo 4,095 — see [`NodeId`]'s documented
    /// limits).
    #[inline]
    pub fn owns(&self, id: NodeId) -> bool {
        self.slot_of(id).is_some()
    }

    /// Returns the live generation of `id`'s slot when the handle belongs to this
    /// document, or `None` when it is out of range, stale or foreign.
    ///
    /// This is the per-slot *local* generation (the arena seed is not included); it is
    /// bumped every time the slot is freed.
    #[inline]
    pub fn generation(&self, id: NodeId) -> Option<u32> {
        self.slot_of(id).map(|slot| self.nodes[slot].generation)
    }

    /// Resolves a handle to its arena slot, validating slot range, occupancy and the
    /// generation encoded in the handle.
    #[inline]
    pub(crate) fn slot_of(&self, id: NodeId) -> Option<usize> {
        let slot = id.index();
        if slot >= self.nodes.len() || !self.occupied[slot] {
            return None;
        }
        if self.nodes[slot].id != id {
            return None;
        }
        Some(slot)
    }

    /// Encodes a local generation into the on-handle (arena-seeded) representation.
    #[inline]
    pub(crate) const fn encode_generation(&self, local_generation: u32) -> u32 {
        (local_generation + self.generation_seed) & GENERATION_MASK
    }

    /// Allocates a node from the free list (or grows the arena) and writes `kind` into it.
    fn alloc_slot(&mut self, kind: NodeKind) -> NodeId {
        let (slot, local_generation) = loop {
            match self.free_list.pop() {
                Some(raw_slot) => {
                    let slot = raw_slot as usize;
                    // A corrupt/invalid free-list entry must be skipped in release too:
                    // handing the slot to a second live node would alias NodeIds (#1467).
                    if slot < self.occupied.len() && !self.occupied[slot] {
                        break (slot, self.generations[slot]);
                    }
                    // Deliberately not a debug_assert: callers may be fuzzing corrupt
                    // arenas, and skipping the bad entry must work in every profile.
                }
                None => {
                    if self.nodes.len() >= MAX_SLOTS {
                        panic!(
                            "Document arena exhausted: at most {MAX_SLOTS} node slots are supported"
                        );
                    }
                    let slot = self.nodes.len();
                    self.nodes.push(tombstone_node(slot, 0));
                    self.generations.push(0);
                    self.occupied.push(false);
                    break (slot, 0);
                }
            }
        };
        let id = NodeId::pack(slot, self.encode_generation(local_generation));
        self.nodes[slot] = Node {
            id,
            generation: local_generation,
            parent: None,
            first_child: None,
            last_child: None,
            prev_sibling: None,
            next_sibling: None,
            kind,
        };
        self.occupied[slot] = true;
        self.live += 1;
        id
    }

    /// Frees `slot`, dropping its payload and making the slot available for reuse.
    ///
    /// Invalid or non-live slots are ignored in all build profiles so a double free,
    /// stale handle or corrupt free-list entry cannot alias a live slot (#1467).
    pub(crate) fn free_slot(&mut self, slot: usize) {
        if slot >= self.nodes.len() || !self.occupied[slot] {
            return;
        }
        self.occupied[slot] = false;
        self.live -= 1;
        self.generations[slot] = (self.generations[slot] + 1) & GENERATION_MASK;
        let tombstone = tombstone_node(slot, self.generations[slot]);
        let removed = std::mem::replace(&mut self.nodes[slot], tombstone);
        // Drop the payload now (Strings, attribute vectors, element data), not when the
        // document is dropped: that is what releases the memory of a removed subtree.
        drop(removed);
        self.free_list.push(slot as u32);
    }

    /// Allocates a new detached node in the arena and returns its [`NodeId`].
    ///
    /// Reuses a free slot when available (see [`Document::free_slots`]).
    pub fn create_node(&mut self, kind: NodeKind) -> NodeId {
        self.alloc_slot(kind)
    }

    /// Convenience helper to allocate an HTML/SVG/MathML element.
    /// If the element is an HTML `<template>`, automatically allocates its inert
    /// `DocumentFragment` and links `template_contents`.
    pub fn create_element(
        &mut self,
        namespace: Namespace,
        local_name: impl Into<String>,
        attributes: Vec<Attribute>,
    ) -> NodeId {
        let mut local_name = local_name.into();
        if namespace == Namespace::Html {
            local_name = local_name.to_ascii_lowercase();
        }
        // #1733: `set_attribute` enforces anti-DoS caps, but embedders may bypass it by
        // passing a huge `Vec<Attribute>` here. Apply the same bounds on construction.
        let mut attributes = attributes;
        attributes.truncate(MAX_ATTRIBUTES_PER_ELEMENT);
        for attribute in &mut attributes {
            if attribute.value.len() > MAX_ATTRIBUTE_VALUE_BYTES {
                let mut end = MAX_ATTRIBUTE_VALUE_BYTES;
                while !attribute.value.is_char_boundary(end) {
                    end -= 1;
                }
                attribute.value.truncate(end);
            }
        }
        let template_contents = if namespace == Namespace::Html && local_name == "template" {
            Some(self.create_node(NodeKind::DocumentFragment))
        } else {
            None
        };
        self.create_node(NodeKind::Element(ElementData {
            namespace,
            prefix: None,
            local_name,
            attributes,
            template_contents,
        }))
    }

    /// Borrows a node by its [`NodeId`].
    ///
    /// # Panics
    ///
    /// Panics with a diagnostic (including the arena id and the reason) when `id` is out of
    /// range, was freed (stale handle) or belongs to another [`Document`]. Use
    /// [`Document::owns`] / [`Document::try_node`] for non-panicking checks.
    #[inline]
    pub fn node(&self, id: NodeId) -> &Node {
        match self.slot_of(id) {
            Some(slot) => &self.nodes[slot],
            None => self.panic_invalid_handle(id),
        }
    }

    /// Mutably borrows a node by its [`NodeId`].
    ///
    /// # Panics
    ///
    /// Panics with the same diagnostics as [`Document::node`] when the handle is invalid.
    #[inline]
    pub fn node_mut(&mut self, id: NodeId) -> &mut Node {
        match self.slot_of(id) {
            Some(slot) => &mut self.nodes[slot],
            None => self.panic_invalid_handle(id),
        }
    }

    /// Non-panicking fallible lookup: returns `None` when `id` is out of range, stale or
    /// belongs to a different document. See [`Document::owns`].
    #[inline]
    pub fn try_node(&self, id: NodeId) -> Option<&Node> {
        self.slot_of(id).map(|slot| &self.nodes[slot])
    }

    /// Non-panicking mutable fallible lookup; see [`Document::try_node`].
    #[inline]
    pub fn try_node_mut(&mut self, id: NodeId) -> Option<&mut Node> {
        self.slot_of(id).map(|slot| &mut self.nodes[slot])
    }

    /// Panics with a human-readable reason for an invalid handle.
    #[cold]
    #[inline(never)]
    fn panic_invalid_handle(&self, id: NodeId) -> ! {
        panic!(
            "NodeId does not belong to this Document (arena #{}): {}",
            self.arena_id,
            self.explain_invalid_handle(id)
        )
    }

    fn explain_invalid_handle(&self, id: NodeId) -> String {
        let slot = id.index();
        if slot >= self.nodes.len() {
            return format!(
                "slot {slot} is out of range (arena has {} slots)",
                self.nodes.len()
            );
        }
        if !self.occupied[slot] {
            return format!(
                "slot {slot} was freed (generation {}); the handle is stale",
                id.generation()
            );
        }
        format!(
            "slot {slot} has generation {}, not {} (stale or foreign handle; this arena seed is {})",
            self.nodes[slot].id.generation(),
            id.generation(),
            self.generation_seed
        )
    }
}
