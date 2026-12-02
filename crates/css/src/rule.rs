//! # W3C CSS Syntax Module Level 3 Rules and Declarations (§5.2)
//!
//! Provides the AST representations for stylesheets, at-rules, style rules, and declarations.

use crate::component_value::{ComponentValue, SimpleBlock};

/// A parsed CSS declaration `property: value [!important]`.
#[derive(Clone, Debug, PartialEq)]
pub struct Declaration {
    /// Property name (ASCII lowercase for standard properties).
    pub name: String,

    pub value: Vec<ComponentValue>,

    pub important: bool,

    pub raw_value: String,
}

impl Declaration {
    pub fn new(name: impl Into<String>, value: Vec<ComponentValue>, important: bool) -> Self {
        let mut name = name.into();
        // CSS property names are ASCII case-insensitive (CSS Syntax §5.4.4): `COLOR: red`
        // must apply like `color: red`. Custom properties are case-sensitive and keep theirs.
        if !name.starts_with("--") {
            name.make_ascii_lowercase();
        }
        let raw_value = serialize_component_values(&value);
        Self {
            name,
            value,
            important,
            raw_value,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct AtRule {
    pub name: String,

    pub prelude: Vec<ComponentValue>,

    pub block: Option<SimpleBlock>,
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct StyleRule {
    pub prelude: Vec<ComponentValue>,

    pub declarations: Vec<Declaration>,

    /// Child rules (for CSS Nesting).
    pub child_rules: Vec<Rule>,
}

/// A CSS rule (either a qualified style rule or an at-rule).
#[derive(Clone, Debug, PartialEq)]
pub enum Rule {
    Style(StyleRule),
    At(AtRule),
}

/// A parsed `@font-face` rule (CSS Fonts Level 4 §4.1).
///
/// This crate performs no I/O: sources are kept exactly as authored (URLs may be
/// relative to the stylesheet base URL) and the consumer (render) resolves, fetches and
/// decodes them gated by `--no-network`/caps.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FontFaceRule {
    /// CSS family name from `font-family` (quotes removed, trimmed).
    pub family: String,

    pub sources: Vec<(String, String)>,

    pub weight: String,

    pub style: String,
    /// Parsed `unicode-range` descriptor (CSS Fonts 4 §4.5) as inclusive
    /// `(start, end)` codepoint intervals, in authored order.
    ///
    /// An empty vector means the descriptor was absent or invalid, so the face
    /// covers the initial range `U+0-10FFFF` (every codepoint).
    pub unicode_ranges: Vec<(u32, u32)>,
}

impl FontFaceRule {
    /// Returns the first `src` URL whose format is `woff2` (case-insensitive).
    pub fn woff2_source(&self) -> Option<&str> {
        self.sources
            .iter()
            .find(|(_, format)| format.eq_ignore_ascii_case("woff2"))
            .map(|(url, _)| url.as_str())
    }
}

/// A parsed `@import` rule (CSS Cascading and Inheritance Level 4 §6.4).
///
/// The URL is kept exactly as authored (it may be relative to the base URL of the importing
/// stylesheet). This crate performs **no network or file I/O**: a consumer such as the
/// `render` crate must resolve the URL, fetch/decode the stylesheet and then insert it before
/// the importing sheet's own rules, gated by [`ImportRule::media`] evaluated with
/// [`crate::media::evaluate`] (see [`crate::StyleCollection::add_import_stylesheet`]).
#[derive(Clone, Debug, PartialEq)]
pub struct ImportRule {
    /// Imported stylesheet URL exactly as authored (may be relative).
    pub url: String,
    /// Cascade layer the imported sheet joins (`layer` / `layer(<name>)`, CSS
    /// Cascading 4 §6.4.3). `Some(vec![])` is the anonymous `layer` keyword.
    pub layer: Option<Vec<String>>,
    /// `supports(<condition>)` gating the import (CSS Cascading 4 §6.4.4), kept as the
    /// condition's component values so it is evaluated with the normal `@supports` parser.
    pub supports: Option<Vec<ComponentValue>>,

    pub media: crate::media::MediaQueryList,
}

/// A parsed CSS stylesheet containing a sequence of rules.
///
/// `@import` rules are collected in [`Stylesheet::imports`] (in document order) instead of
/// appearing in [`Stylesheet::rules`]; imports placed after a non-import rule are ignored, as
/// required by the spec. Resolving the URLs is the consumer's responsibility (no I/O here).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Stylesheet {
    pub imports: Vec<ImportRule>,

    pub font_faces: Vec<FontFaceRule>,

    pub keyframes: Vec<KeyframesRule>,
    pub rules: Vec<Rule>,
}

/// One keyframe selector (`from`, `to` or `<percentage>`) block (CSS Animations 1 §3).
#[derive(Clone, Debug, PartialEq)]
pub struct Keyframe {
    pub offsets: Vec<f32>,

    pub declarations: Vec<Declaration>,
}

/// An `@keyframes <name>` rule (CSS Animations 1 §3).
#[derive(Clone, Debug, PartialEq)]
pub struct KeyframesRule {
    pub name: String,

    pub frames: Vec<Keyframe>,
}

pub use crate::serialize::serialize_component_values;
