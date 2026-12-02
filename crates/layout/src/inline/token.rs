//! Shared inline token type (CSS 2.2 §9.4.2).
//!
//! Defined below the token collectors so both `tokens` and `tokenize_text`
//! depend on this leaf module instead of on each other.
use super::*;

#[derive(Clone, Debug)]
pub(crate) enum InlineToken {
    BoxStart {
        node_id: NodeId,
        style: u32,
        is_pseudo: bool,
    },

    BoxEnd {
        node_id: NodeId,
        style: u32,
        is_pseudo: bool,
    },

    Word {
        start: usize,
        end: usize,
        width: f32,
        style: u32,

        ascent: f32,
        descent: f32,
    },

    Space {
        text: char,
        width: f32,
        style: u32,
        ascent: f32,
        descent: f32,
        collapsible: bool,
        allow_wrap: bool,
    },

    HyphenationPoint {
        style: u32,
    },

    ForcedBreak,
    /// A floated box met in the inline stream (CSS 2.2 §9.5).
    ///
    /// The box itself is handed to the line breaker out of band: it is placed out of
    /// flow at the top of the line being built and never becomes part of a line box.
    /// The marker keeps the source order so floats are positioned before the content
    /// that follows them.
    Float,
    /// An atomic inline-level box: `display: inline-block` or a replaced element
    /// (CSS 2.2 §9.2.1.1, §10.3.9). It participates in the line as a single unit.
    Atomic {
        layout_box: Box<LayoutBox>,

        width: f32,

        height: f32,

        baseline: f32,
        vertical_align: VerticalAlign,
    },
}
