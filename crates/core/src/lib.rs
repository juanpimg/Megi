//! # Megi DOM (`dom`)
//!
//! Document-Owned Contiguous Arena DOM with Intrusive Doubly-Linked Indices, generation-
//! checked handles, slot reuse and iteratively-safe traversals.
//!
//! Instead of `Rc<RefCell<Node>>` (which suffers from heap fragmentation, dynamic
//! `BorrowMutError` panics during the HTML5 Adoption Agency Algorithm and foster
//! parenting, reference cycle leaks, and recursive drop stack overflows), Megi stores
//! all DOM nodes in a contiguous `Vec<Node>` owned by [`Document`].
//!
//! Each node is addressed via a 32-bit [`NodeId`] (`NonZeroU32`), and tree edges are
//! maintained using five `Option<NodeId>` fields (`parent`, `first_child`, `last_child`,
//! `prev_sibling`, `next_sibling`) occupying 20 bytes total per node via Rust's niche
//! optimization. All tree mutations (`append_child`, `insert_before`, `detach`,
//! `reparent_children`, `append_text`) execute in strict `O(1)` time.
//!
//! ## Arena identity, generations and removal
//!
//! A [`NodeId`] packs a 20-bit slot index plus a 12-bit generation into 4 bytes, so
//! `Option<NodeId>` stays 4 bytes too. Generations are seeded per arena, which gives three
//! guarantees:
//!
//! - **stale handles are rejected**: [`Document::remove_node`] / [`Document::remove_subtree`]
//!   bump the slot generation and push the slot onto a free list; the old handle then makes
//!   [`Document::node`] panic and [`Document::try_node`] return `None`;
//! - **foreign handles are rejected** (best effort; see [`Document::owns`]): the per-arena
//!   seed is mixed into the generation bits, so a handle from another document generally
//!   mismatches. The 12-bit generation space is the documented limit of this check;
//! - **memory is released**: removed payloads (`String`s, attributes) are dropped
//!   immediately and slots are reused by [`Document::create_node`] instead of growing the
//!   arena. The HTML parser never removes nodes, so parsed documents keep their historical
//!   `len() == allocated()` behaviour.
//!
//! ## Traversals and validation
//!
//! [`Document::descendants`] is an iterative pre-order walk (explicit heap stack + visited
//! set), [`Document::ancestors`] is bounded by the live-node count, and both terminate on
//! corrupted cyclic links instead of hanging. [`Document::validate_invariants`] is an
//! `O(live nodes)` debugging tool that checks arena bookkeeping, handle generation, tree
//! link symmetry, template-contents linkage and parent-chain acyclicity (detached subtrees
//! are allowed: the parser creates nodes before inserting them).
//!
//! [`Document::estimate_bytes`] provides a rough memory estimate for anti-DoS budgets.

#![forbid(unsafe_code)]

pub mod geometry;
pub mod iter;

pub mod terminal_text;

mod clone;
mod document;
mod mutation;
mod node;
mod query;
mod validation;

#[cfg(test)]
mod unit_tests;

pub use geometry::{Dimensions, EdgeSizes, Rect};
pub use iter::{AncestorsIter, ChildrenIter, DescendantsIter};
pub use node::{
    Attribute, DomError, ElementData, MAX_ATTRIBUTE_VALUE_BYTES, MAX_ATTRIBUTES_PER_ELEMENT,
    Namespace, Node, NodeKind, QuirksMode,
};

use std::fmt;
use std::num::NonZeroU32;
use std::sync::atomic::{AtomicU64, Ordering};

/// Number of low bits of a [`NodeId`] reserved for the arena slot index.
///
/// The remaining 12 bits store the slot's generation, so a handle is
/// `(slot | generation)` packed into one non-zero `u32` (4 bytes, with a niche so
/// `Option<NodeId>` is also 4 bytes). This caps a document at 1,048,575 arena slots
/// (far above the HTML parser's 1,000,000-node default `ParseOptions::max_nodes`) while
/// making stale handles detectable.
const SLOT_BITS: u32 = 20;
const SLOT_MASK: u32 = (1 << SLOT_BITS) - 1;
const GENERATION_MASK: u32 = (1 << (32 - SLOT_BITS)) - 1;

pub const MAX_SLOTS: usize = SLOT_MASK as usize;

pub const MAX_CLONE_NODES: usize = 1 << 16;

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct NodeId(NonZeroU32);

impl NodeId {
    #[inline]
    const fn pack(slot: usize, generation: u32) -> Self {
        let raw = ((slot as u32 + 1) & SLOT_MASK) | ((generation & GENERATION_MASK) << SLOT_BITS);
        match NonZeroU32::new(raw) {
            Some(value) => Self(value),
            None => panic!("NodeId cannot be zero"),
        }
    }

    #[inline]
    pub const fn from_index(idx: usize) -> Self {
        if idx >= MAX_SLOTS {
            return Self(match NonZeroU32::new(1 << SLOT_BITS) {
                Some(value) => value,
                None => panic!("NodeId sentinel cannot be zero"),
            });
        }
        Self::pack(idx, 0)
    }

    #[inline]
    pub const fn index(self) -> usize {
        let slot_field = self.0.get() & SLOT_MASK;
        if slot_field == 0 {
            usize::MAX
        } else {
            (slot_field - 1) as usize
        }
    }

    #[inline]
    pub const fn slot(self) -> usize {
        self.index()
    }

    #[inline]
    pub const fn generation(self) -> u32 {
        self.0.get() >> SLOT_BITS
    }

    #[inline]
    pub const fn get(self) -> u32 {
        self.0.get()
    }

    /// Reconstructs a handle from a raw value previously returned by [`NodeId::get`].
    ///
    /// #2136: bridges that carry the full packed handle (e.g. AccessKit publishes it as a
    /// `u64`) must restore the generation too — routing such a value through
    /// [`NodeId::from_index`] drops the generation and yields a stale/foreign handle that
    /// every document rejects. A zero raw value is not a valid handle and returns `None`.
    #[inline]
    pub const fn from_raw(raw: u32) -> Option<Self> {
        match NonZeroU32::new(raw) {
            Some(value) => Some(Self(value)),
            None => None,
        }
    }
}

impl fmt::Debug for NodeId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "NodeId(slot={}, generation={})",
            self.index(),
            self.generation()
        )
    }
}

fn tombstone_node(slot: usize, local_generation: u32) -> Node {
    Node {
        id: NodeId::pack(slot, 0),
        generation: local_generation,
        parent: None,
        first_child: None,
        last_child: None,
        prev_sibling: None,
        next_sibling: None,
        kind: NodeKind::Text(String::new()),
    }
}

fn node_payload_bytes(node: &Node) -> usize {
    match &node.kind {
        NodeKind::Text(text) | NodeKind::Comment(text) => text.capacity(),
        NodeKind::Doctype {
            name,
            public_id,
            system_id,
        } => name.capacity() + public_id.capacity() + system_id.capacity(),
        NodeKind::ProcessingInstruction { target, data } => target.capacity() + data.capacity(),
        NodeKind::Element(element) => {
            let mut bytes = element.local_name.capacity()
                + element.prefix.as_ref().map_or(0, String::capacity)
                + element.attributes.capacity() * std::mem::size_of::<Attribute>();
            for attribute in &element.attributes {
                bytes += attribute.local_name.capacity()
                    + attribute.value.capacity()
                    + attribute.prefix.as_ref().map_or(0, String::capacity);
            }
            bytes
        }
        NodeKind::Document | NodeKind::DocumentFragment => 0,
    }
}

/// Snapshot of a constructed stylesheet adopted by a document.
///
/// CSSOM §3.1 keeps adopted sheets outside the node tree; the document stores
/// the serialized text plus the flags that affect the cascade so consumers
/// (renderer, bindings) do not need to know about each other. The snapshot is
/// immutable once built: a sheet is only ever replaced whole, through
/// [`Document::set_adopted_style_sheets`], so no caller can leave a document
/// holding half-updated rules.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AdoptedStyleSheet {
    css_text: String,
    media: String,
    disabled: bool,
}

impl AdoptedStyleSheet {
    #[must_use]
    pub fn new(css_text: String, media: String, disabled: bool) -> Self {
        Self {
            css_text,
            media,
            disabled,
        }
    }

    #[must_use]
    pub fn css_text(&self) -> &str {
        &self.css_text
    }

    #[must_use]
    pub fn media(&self) -> &str {
        &self.media
    }

    #[must_use]
    pub fn disabled(&self) -> bool {
        self.disabled
    }

    #[must_use]
    pub fn estimate_bytes(&self) -> usize {
        std::mem::size_of::<Self>() + self.css_text.capacity() + self.media.capacity()
    }
}

/// Document-Owned Contiguous Arena holding all nodes in a DOM tree.
///
/// The arena stores live nodes contiguously in `nodes` plus per-slot bookkeeping:
///
/// - `generations`: local generation of each slot (bumped on free, used to reject stale
///   handles);
/// - `occupied`: whether a slot currently holds a live node;
/// - `free_list`: LIFO list of reusable slots, so `create_node` after `remove_node` /
///   `remove_subtree` does not grow the arena;
/// - `arena_id` / `generation_seed`: process-unique arena identity, mixed into the
///   generation bits of [`NodeId`] so handles from other documents are rejected.
///
/// Cloning a `Document` copies the arena bit for bit (same identity seed): the handles stay
/// valid in both copies, but each copy owns independent nodes from then on.
#[derive(Clone, Debug)]
pub struct Document {
    nodes: Vec<Node>,
    generations: Vec<u32>,
    occupied: Vec<bool>,
    free_list: Vec<u32>,
    live: usize,
    root: NodeId,
    arena_id: u64,
    generation_seed: u32,
    adopted_style_sheets: Vec<AdoptedStyleSheet>,
    defined_custom_elements: std::collections::BTreeSet<String>,
    pub quirks_mode: QuirksMode,
}

static NEXT_ARENA_ID: AtomicU64 = AtomicU64::new(1);

fn next_arena_id() -> u64 {
    NEXT_ARENA_ID.fetch_add(1, Ordering::Relaxed)
}

impl Default for Document {
    fn default() -> Self {
        Self::new()
    }
}
