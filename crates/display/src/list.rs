//! The display list and its spatial/clip node side tables.

use crate::{ClipId, ClipNode, DisplayItem, SpatialId, SpatialNode};

/// Hard upper bound on the number of items a [`DisplayList`] may hold.
///
/// Painting stops appending new instructions once the list reaches this size
/// (deterministic truncation). The cap bounds memory on hostile/pathological
/// documents (WP-4.12): a real 1 MiB page produces ~25 k items, so 5 M is a
/// four-orders-of-magnitude safety margin, not a layout/quality limit.
pub const MAX_DISPLAY_LIST_ITEMS: usize = 5_000_000;

/// Hard upper bound on distinct spatial or clip nodes interned per list.
///
/// Beyond this, producers fall back to the push/pop forms, which are always
/// correct. The cap keeps node interning (a linear scan over the side table)
/// bounded on hostile documents while leaving room for far more distinct
/// transforms/clips than any real page uses.
pub const MAX_NODE_TABLE_ENTRIES: usize = 4096;

/// A sequential list of [`DisplayItem`]s plus the node side tables they may
/// reference, ready for 2D software or hardware rasterization.
///
/// Items reference [`SpatialId`]/[`ClipId`] entries through
/// [`DisplayItem::PushSpatial`] and [`DisplayItem::PushClipNode`]; the older
/// push/pop forms stay valid and need no side tables.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct DisplayList {
    pub items: Vec<DisplayItem>,
    /// Spatial nodes referenced by [`DisplayItem::PushSpatial`].
    pub spatial_nodes: Vec<SpatialNode>,
    /// Clip nodes referenced by [`DisplayItem::PushClipNode`].
    pub clip_nodes: Vec<ClipNode>,
}

impl DisplayList {
    /// Creates a new, empty display list.
    pub const fn new() -> Self {
        Self {
            items: Vec::new(),
            spatial_nodes: Vec::new(),
            clip_nodes: Vec::new(),
        }
    }

    /// Creates a display list with pre-reserved item capacity.
    ///
    /// Reserving avoids repeated reallocations of the (relatively large)
    /// [`DisplayItem`] enum when the painter can estimate the item count; the
    /// capacity is clamped to [`MAX_DISPLAY_LIST_ITEMS`].
    pub fn with_capacity(capacity: usize) -> Self {
        Self {
            items: Vec::with_capacity(capacity.min(MAX_DISPLAY_LIST_ITEMS)),
            spatial_nodes: Vec::new(),
            clip_nodes: Vec::new(),
        }
    }

    /// Appends a new display item to the list.
    ///
    /// Appends are silently dropped once [`MAX_DISPLAY_LIST_ITEMS`] is reached;
    /// see the constant documentation for the rationale.
    pub fn push(&mut self, item: DisplayItem) {
        if self.items.len() < MAX_DISPLAY_LIST_ITEMS {
            self.items.push(item);
        }
    }

    /// Returns the number of display items.
    pub fn len(&self) -> usize {
        self.items.len()
    }

    /// Returns true if the display list contains no items.
    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    /// Returns an iterator over the display items.
    pub fn iter(&self) -> std::slice::Iter<'_, DisplayItem> {
        self.items.iter()
    }

    /// Returns the already-interned id of `node`, if any.
    pub fn spatial_id(&self, node: &SpatialNode) -> Option<SpatialId> {
        self.spatial_nodes
            .iter()
            .position(|existing| existing == node)
            .map(|index| SpatialId::from_index(index as u32))
    }

    /// Returns the already-interned id of `node`, if any.
    pub fn clip_id(&self, node: &ClipNode) -> Option<ClipId> {
        self.clip_nodes
            .iter()
            .position(|existing| existing == node)
            .map(|index| ClipId::from_index(index as u32))
    }

    /// Interns `node`, returning its id, or `None` once the side table is full.
    ///
    /// Equal nodes always get the same id (exact bit equality of the fields),
    /// so a scroll or transform shared by many items is stored once. Callers
    /// fall back to [`DisplayItem::PushTransform`] on `None`.
    pub fn try_intern_spatial(&mut self, node: SpatialNode) -> Option<SpatialId> {
        if let Some(id) = self.spatial_id(&node) {
            return Some(id);
        }
        if self.spatial_nodes.len() >= MAX_NODE_TABLE_ENTRIES {
            return None;
        }
        let id = SpatialId::from_index(self.spatial_nodes.len() as u32);
        self.spatial_nodes.push(node);
        Some(id)
    }

    /// Interns `node`, returning its id, or `None` once the side table is full.
    ///
    /// Callers fall back to [`DisplayItem::PushClip`] on `None`.
    pub fn try_intern_clip(&mut self, node: ClipNode) -> Option<ClipId> {
        if let Some(id) = self.clip_id(&node) {
            return Some(id);
        }
        if self.clip_nodes.len() >= MAX_NODE_TABLE_ENTRIES {
            return None;
        }
        let id = ClipId::from_index(self.clip_nodes.len() as u32);
        self.clip_nodes.push(node);
        Some(id)
    }

    /// Resolves a spatial id to its node.
    pub fn spatial_node(&self, id: SpatialId) -> Option<&SpatialNode> {
        self.spatial_nodes.get(id.index())
    }

    /// Resolves a clip id to its node.
    pub fn clip_node(&self, id: ClipId) -> Option<&ClipNode> {
        self.clip_nodes.get(id.index())
    }

    /// Appends `other`'s items and node tables, remapping ids so that every
    /// reference resolves in `self`.
    ///
    /// Used to merge the display lists painted by parallel workers: worker
    /// ids are local to each worker list, so they cannot be copied verbatim.
    /// Nodes are merged in worker order (which is painting order), and equal
    /// nodes deduplicate, so the merged tables match a sequential paint.
    pub fn merge(&mut self, other: DisplayList) {
        let DisplayList {
            items,
            spatial_nodes,
            clip_nodes,
        } = other;
        let spatial_remap: Vec<SpatialId> = spatial_nodes
            .into_iter()
            .map(|node| self.intern_spatial_unbounded(node))
            .collect();
        let clip_remap: Vec<ClipId> = clip_nodes
            .into_iter()
            .map(|node| self.intern_clip_unbounded(node))
            .collect();
        for mut item in items {
            remap_item_nodes(&mut item, &spatial_remap, &clip_remap);
            self.push(item);
        }
    }

    /// Interns without the side-table cap (merge must never drop a reference).
    fn intern_spatial_unbounded(&mut self, node: SpatialNode) -> SpatialId {
        if let Some(id) = self.spatial_id(&node) {
            return id;
        }
        let id = SpatialId::from_index(self.spatial_nodes.len() as u32);
        self.spatial_nodes.push(node);
        id
    }

    /// Interns without the side-table cap (merge must never drop a reference).
    fn intern_clip_unbounded(&mut self, node: ClipNode) -> ClipId {
        if let Some(id) = self.clip_id(&node) {
            return id;
        }
        let id = ClipId::from_index(self.clip_nodes.len() as u32);
        self.clip_nodes.push(node);
        id
    }
}

/// Rewrites node references inside one item (recursing into embedded groups).
fn remap_item_nodes(item: &mut DisplayItem, spatial: &[SpatialId], clip: &[ClipId]) {
    match item {
        DisplayItem::PushSpatial { id } => {
            if let Some(mapped) = spatial.get(id.index()) {
                *id = *mapped;
            }
        }
        DisplayItem::PushClipNode { id } => {
            if let Some(mapped) = clip.get(id.index()) {
                *id = *mapped;
            }
        }
        DisplayItem::EffectGroup { items, .. } | DisplayItem::OpacityGroup { items, .. } => {
            for item in items {
                remap_item_nodes(item, spatial, clip);
            }
        }
        _ => {}
    }
}

impl<'a> IntoIterator for &'a DisplayList {
    type Item = &'a DisplayItem;
    type IntoIter = std::slice::Iter<'a, DisplayItem>;

    fn into_iter(self) -> Self::IntoIter {
        self.iter()
    }
}

impl IntoIterator for DisplayList {
    type Item = DisplayItem;
    type IntoIter = std::vec::IntoIter<DisplayItem>;

    fn into_iter(self) -> Self::IntoIter {
        self.items.into_iter()
    }
}
