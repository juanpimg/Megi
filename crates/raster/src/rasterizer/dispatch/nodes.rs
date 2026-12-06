//! Resolution of display-list node references while painting.

use super::*;

/// Read-only node side tables of the display list being painted.
///
/// Items may reference spatial nodes (transform + scroll offset) and clip
/// nodes instead of embedding a `PushTransform`/`PushClip` pair per painted
/// rectangle. Nested group items are painted into buffers with the same tables,
/// so the references stay resolvable at every recursion level.
#[derive(Clone, Copy, Default)]
pub(crate) struct NodeTables<'a> {
    spatial: &'a [SpatialNode],
    clip: &'a [ClipNode],
}

impl<'a> NodeTables<'a> {
    /// Borrows the side tables of `list`.
    pub(crate) fn new(list: &'a DisplayList) -> Self {
        Self {
            spatial: &list.spatial_nodes,
            clip: &list.clip_nodes,
        }
    }

    /// Effective matrix of `id` (transform composed with scroll offset).
    ///
    /// A dangling reference resolves to the identity so a truncated or
    /// hand-built list still paints, exactly like a missing push.
    pub(crate) fn spatial_matrix(self, id: SpatialId) -> [f32; 6] {
        self.spatial
            .get(id.index())
            .map(SpatialNode::matrix)
            .unwrap_or(SpatialNode::IDENTITY)
    }

    /// Clip rectangle of `id`, or `None` for a dangling reference.
    pub(crate) fn clip_rect(self, id: ClipId) -> Option<Rect> {
        self.clip.get(id.index()).map(|node| node.rect)
    }
}
