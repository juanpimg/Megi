use crate::{
    Attribute, Document, ElementData, GENERATION_MASK, MAX_ATTRIBUTE_VALUE_BYTES,
    MAX_ATTRIBUTES_PER_ELEMENT, MAX_SLOTS, Namespace, Node, NodeId, NodeKind, QuirksMode,
    next_arena_id, node_payload_bytes, tombstone_node,
};

impl Document {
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
            quirks_mode: QuirksMode::NoQuirks,
        }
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

    pub fn defined_custom_element_names(&self) -> impl Iterator<Item = &str> + '_ {
        self.defined_custom_elements.iter().map(String::as_str)
    }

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

    #[inline]
    pub fn is_empty(&self) -> bool {
        self.live == 0
    }

    #[inline]
    pub fn allocated(&self) -> usize {
        self.nodes.len()
    }

    #[inline]
    pub fn free_slots(&self) -> usize {
        self.free_list.len()
    }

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

    pub const fn arena_id(&self) -> u64 {
        self.arena_id
    }

    #[inline]
    pub fn owns(&self, id: NodeId) -> bool {
        self.slot_of(id).is_some()
    }

    #[inline]
    pub fn generation(&self, id: NodeId) -> Option<u32> {
        self.slot_of(id).map(|slot| self.nodes[slot].generation)
    }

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

    #[inline]
    pub(crate) const fn encode_generation(&self, local_generation: u32) -> u32 {
        (local_generation + self.generation_seed) & GENERATION_MASK
    }

    fn alloc_slot(&mut self, kind: NodeKind) -> NodeId {
        let (slot, local_generation) = loop {
            match self.free_list.pop() {
                Some(raw_slot) => {
                    let slot = raw_slot as usize;

                    if slot < self.occupied.len() && !self.occupied[slot] {
                        break (slot, self.generations[slot]);
                    }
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

    pub(crate) fn free_slot(&mut self, slot: usize) {
        if slot >= self.nodes.len() || !self.occupied[slot] {
            return;
        }
        self.occupied[slot] = false;
        self.live -= 1;
        self.generations[slot] = (self.generations[slot] + 1) & GENERATION_MASK;
        let tombstone = tombstone_node(slot, self.generations[slot]);
        let removed = std::mem::replace(&mut self.nodes[slot], tombstone);

        drop(removed);
        self.free_list.push(slot as u32);
    }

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

    #[inline]
    pub fn node(&self, id: NodeId) -> &Node {
        match self.slot_of(id) {
            Some(slot) => &self.nodes[slot],
            None => self.panic_invalid_handle(id),
        }
    }

    #[inline]
    pub fn node_mut(&mut self, id: NodeId) -> &mut Node {
        match self.slot_of(id) {
            Some(slot) => &mut self.nodes[slot],
            None => self.panic_invalid_handle(id),
        }
    }

    #[inline]
    pub fn try_node(&self, id: NodeId) -> Option<&Node> {
        self.slot_of(id).map(|slot| &self.nodes[slot])
    }

    #[inline]
    pub fn try_node_mut(&mut self, id: NodeId) -> Option<&mut Node> {
        self.slot_of(id).map(|slot| &mut self.nodes[slot])
    }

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
