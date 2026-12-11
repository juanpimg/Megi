//! Shadow DOM: roots, slot distribution and composed-tree retargeting.
//!
//! WHATWG DOM §2.9 (retargeting) and §4.8 (shadow trees, slots).

use crate::{Document, DomError, Namespace, NodeId, NodeKind, ShadowRootData, ShadowRootMode};

impl Document {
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

    /// Every `(host, shadow root)` pair, sorted by host handle for determinism.
    pub fn shadow_root_entries(&self) -> Vec<(NodeId, NodeId)> {
        let mut entries: Vec<(NodeId, NodeId)> = self
            .shadow_roots
            .iter()
            .map(|(host, data)| (*host, data.root))
            .collect();
        entries.sort_by_key(|(host, _)| host.get());
        entries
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
        // Bound by arena size so a corrupted parent cycle (#2149) terminates.
        for _ in 0..=self.nodes.len() {
            match self.try_node(current)?.parent {
                Some(parent) => current = parent,
                None => return Some(current),
            }
        }
        Some(current)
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
        // One iteration per shadow boundary; bound by arena size so a
        // host cycle (#2149) terminates.
        for _ in 0..=self.nodes.len() {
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
        current
    }

    /// Slot that `node` is assigned to, even inside a closed shadow tree.
    ///
    /// Internal consumers (style matching for `::slotted()`) need the real
    /// assignment; the public `assignedSlot` getter hides closed roots. When
    /// the shadow trees were already materialized into the light tree, the
    /// recorded distribution is used.
    pub fn slotted_slot(&self, node: NodeId) -> Option<NodeId> {
        self.live_slotted_slot(node)
            .or_else(|| self.slot_records.get(&node).copied())
    }

    fn live_slotted_slot(&self, node: NodeId) -> Option<NodeId> {
        let name = self.slotable_requested_name(node)?;
        let host = self.try_node(node)?.parent?;
        let data = self.shadow_root_data(host)?;
        // Manual assignment wins over the slot-name distribution.
        self.manual_slot_owner(data.root, node)
            .or_else(|| self.first_slot_named(data.root, &name))
    }

    /// Snapshots the current distribution so `::slotted()` matching survives
    /// flattening (the shadow trees are materialized into the light tree).
    pub fn record_slot_distribution(&mut self) {
        let mut records = std::collections::HashMap::new();
        for (_, root) in self.shadow_root_entries() {
            for slot in self.descendants(root) {
                if self.slot_name(slot).is_none() {
                    continue;
                }
                for node in self.assigned_nodes(slot) {
                    records.entry(node).or_insert(slot);
                }
            }
        }
        self.slot_records = records;
    }

    /// WHATWG DOM §4.8.5: slot that `node` is assigned to, if any.
    ///
    /// `assignedSlot` hides slots of closed shadow roots, like the web.
    pub fn assigned_slot(&self, node: NodeId) -> Option<NodeId> {
        let slot = self.slotted_slot(node)?;
        let host = self.try_node(node)?.parent?;
        if self.shadow_root_data(host)?.mode == ShadowRootMode::Closed {
            return None;
        }
        Some(slot)
    }
}
