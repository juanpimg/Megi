//! Spatial and clip node trees for the display-list contract.
//!
//! Modern rendering engines do not bake every transform and clip rectangle
//! into each painted primitive. Instead the display list keeps two side
//! tables - *spatial* nodes (transforms, scroll offsets, sticky adjustments)
//! and *clip* nodes (rectangles with optional corner radii) - and items
//! reference them by id. Scrolling a container then only moves a spatial node,
//! and changing a clip only rewrites a clip node, without relaying out or
//! repainting the subtree.
//!
//! This mirrors Servo/WebRender's `SpatialId`/`ClipChainId` model and WebKit's
//! container → scrolling container → scrolled contents boxes. The push/pop
//! forms ([`crate::DisplayItem::PushTransform`], [`crate::DisplayItem::PushClip`])
//! remain the fallback and keep every existing producer working.

use crate::Rect;
use megi_css::BorderRadii;

/// Identifier of a [`SpatialNode`] in a [`crate::DisplayList`]'s side table.
///
/// Ids are stable within one display list and are assigned in first-use order,
/// so equal node sequences intern to equal ids deterministically.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct SpatialId(u32);

impl SpatialId {
    /// Creates an id from a side-table index (used by producers that own the
    /// table, e.g. after merging worker display lists).
    pub const fn from_index(index: u32) -> Self {
        Self(index)
    }

    /// The side-table index this id refers to.
    pub const fn index(self) -> usize {
        self.0 as usize
    }
}

/// Identifier of a [`ClipNode`] in a [`crate::DisplayList`]'s side table.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ClipId(u32);

impl ClipId {
    /// Creates an id from a side-table index.
    pub const fn from_index(index: u32) -> Self {
        Self(index)
    }

    /// The side-table index this id refers to.
    pub const fn index(self) -> usize {
        self.0 as usize
    }
}

/// What a [`SpatialNode`] represents.
///
/// The kind is descriptive metadata: consumers resolve every node to its
/// effective matrix, but producers and future scroll/sticky machinery use the
/// kind to decide which nodes may be updated without repainting.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SpatialKind {
    /// A reference frame with no transform of its own.
    ReferenceFrame,
    /// A CSS `transform` applied to a stacking context.
    Transform,
    /// A scroll container: the offset translates the scrolled contents.
    Scroll,
    /// A sticky-positioned box's adjustment within its containing block.
    Sticky,
}

/// One reusable coordinate-space node.
///
/// The effective matrix is `transform` composed with the scroll translation:
/// `matrix = transform * translate(scroll_offset)`. Scrolling therefore only
/// changes `scroll_offset` on one node instead of rewriting every rectangle in
/// the scrolled subtree.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SpatialNode {
    /// 2D affine transform `[a, b, c, d, e, f]` (CSS Transforms 1 §6).
    pub transform: [f32; 6],
    /// Scroll offset in CSS px, applied as a translation after `transform`.
    pub scroll_offset: (f32, f32),
    /// What this node represents.
    pub kind: SpatialKind,
}

impl SpatialNode {
    /// Identity matrix used by reference frames and missing nodes.
    pub const IDENTITY: [f32; 6] = [1.0, 0.0, 0.0, 1.0, 0.0, 0.0];

    /// A reference frame with no transform.
    pub const fn reference_frame() -> Self {
        Self {
            transform: Self::IDENTITY,
            scroll_offset: (0.0, 0.0),
            kind: SpatialKind::ReferenceFrame,
        }
    }

    /// A CSS transform node.
    pub const fn transform(matrix: [f32; 6]) -> Self {
        Self {
            transform: matrix,
            scroll_offset: (0.0, 0.0),
            kind: SpatialKind::Transform,
        }
    }

    /// A scroll node whose offset translates the scrolled contents.
    pub const fn scroll(offset_x: f32, offset_y: f32) -> Self {
        Self {
            transform: Self::IDENTITY,
            scroll_offset: (offset_x, offset_y),
            kind: SpatialKind::Scroll,
        }
    }

    /// The effective 2x3 matrix including the scroll translation.
    ///
    /// Composing `transform * translate(scroll_offset)` gives
    /// `[a, b, c, d, a*dx + c*dy + e, b*dx + d*dy + f]`.
    pub fn matrix(&self) -> [f32; 6] {
        let [a, b, c, d, e, f] = self.transform;
        let (dx, dy) = self.scroll_offset;
        // Naive multiply-add, matching the rasterizer's `compose_transform`
        // bit for bit so a node paints exactly like the equivalent push/pop.
        [a, b, c, d, a * dx + c * dy + e, b * dx + d * dy + f]
    }
}

/// One reusable clipping node.
///
/// `radii` is carried for producers that clip rounded boxes; the rasterizer's
/// clip stack resolves the rectangle today (rounded clips keep using
/// [`crate::DisplayItem::PushRoundedGroup`]).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ClipNode {
    /// Clip rectangle in CSS px, in the coordinate space of the active
    /// spatial node.
    pub rect: Rect,
    /// Corner radii of the clip (CSS Overflow 3 §3).
    pub radii: BorderRadii,
}

impl ClipNode {
    /// A plain rectangular clip node.
    pub fn rect(rect: Rect) -> Self {
        Self {
            rect,
            radii: BorderRadii::default(),
        }
    }

    /// A rounded clip node.
    pub fn rounded(rect: Rect, radii: BorderRadii) -> Self {
        Self { rect, radii }
    }

    /// True when every corner radius is zero.
    pub fn is_rect(&self) -> bool {
        self.radii == BorderRadii::default()
    }
}
