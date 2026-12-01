//! # W3C CSS Syntax Module Level 3 Rules and Declarations (§5.2)
//!
//! Provides the AST representations for stylesheets, at-rules, style rules, and declarations.

use crate::component_value::{ComponentValue, SimpleBlock};

/// A parsed CSS declaration `property: value [!important]`.
#[derive(Clone, Debug, PartialEq)]
pub struct Declaration {
    /// Property name (ASCII lowercase for standard properties).
    pub name: String,

    /// Parsed component values comprising the declaration value.
    pub value: Vec<ComponentValue>,

    /// Whether the `!important` flag was specified.
    pub important: bool,

    /// Normalized string representation of the declaration's value.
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

/// An at-rule (`@media`, `@import`, `@keyframes`, etc.).
#[derive(Clone, Debug, PartialEq)]
pub struct AtRule {
    /// Name of the at-rule without `@` (e.g. `"media"`, `"import"`).
    pub name: String,

    /// Prelude component values before the block or semicolon.
    pub prelude: Vec<ComponentValue>,

    /// Optional block attached to this at-rule.
    pub block: Option<SimpleBlock>,
}

/// A qualified style rule (`selector { declarations }`).
#[derive(Clone, Debug, PartialEq, Default)]
pub struct StyleRule {
    /// Prelude component values representing selector(s).
    pub prelude: Vec<ComponentValue>,

    /// Declarations contained inside the rule's block.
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
    /// `src` entries in authored order as `(url, format)`; `format` is empty when the
    /// `format()` function is absent.
    pub sources: Vec<(String, String)>,
    /// Normalized `font-weight` ("400" when absent; "normal"→"400", "bold"→"700").
    pub weight: String,
    /// Normalized `font-style` ("normal" when absent).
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
    /// Media query list gating the imported sheet; empty means "all media".
    pub media: crate::media::MediaQueryList,
}

/// A parsed CSS stylesheet containing a sequence of rules.
///
/// `@import` rules are collected in [`Stylesheet::imports`] (in document order) instead of
/// appearing in [`Stylesheet::rules`]; imports placed after a non-import rule are ignored, as
/// required by the spec. Resolving the URLs is the consumer's responsibility (no I/O here).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Stylesheet {
    /// `@import` rules found at the beginning of the stylesheet, in order.
    pub imports: Vec<ImportRule>,
    /// `@font-face` rules found in the stylesheet, in document order.
    pub font_faces: Vec<FontFaceRule>,
    /// `@keyframes` rules found in the stylesheet, in document order.
    pub keyframes: Vec<KeyframesRule>,
    pub rules: Vec<Rule>,
}

/// One keyframe selector (`from`, `to` or `<percentage>`) block (CSS Animations 1 §3).
#[derive(Clone, Debug, PartialEq)]
pub struct Keyframe {
    /// Normalized offsets in `0.0..=1.0` (`from` = 0, `to` = 1); a selector list yields
    /// several offsets for the same declarations.
    pub offsets: Vec<f32>,
    /// Declarations of this keyframe (shorthands kept as authored; expanded by the cascade
    /// consumer when the animation is applied).
    pub declarations: Vec<Declaration>,
}

/// An `@keyframes <name>` rule (CSS Animations 1 §3).
#[derive(Clone, Debug, PartialEq)]
pub struct KeyframesRule {
    /// Animation name (quotes stripped, trimmed).
    pub name: String,
    /// Keyframes in authored order.
    pub frames: Vec<Keyframe>,
}

/// Serializes an identifier so that re-tokenizing the output yields the same decoded value
/// (CSSOM "serialize an identifier"). The cascade re-serializes style-rule preludes and
/// re-parses the resulting text as selectors, so an author's escapes (`.md\:flex`) must
/// survive that round-trip; without them the identifier decays into a different token run.
fn push_serialized_ident(out: &mut String, ident: &str) {
    let mut chars = ident.chars().peekable();
    let mut index = 0usize;
    while let Some(ch) = chars.next() {
        let first = index == 0;
        match ch {
            '\0' => out.push('\u{FFFD}'),
            c if c.is_ascii_control() => push_hex_escape(out, c as u32),
            c if first && c.is_ascii_digit() => push_hex_escape(out, c as u32),
            '-' if first && chars.peek().is_none() => push_hex_escape(out, '-' as u32),
            c if index == 1 && c.is_ascii_digit() && ident.starts_with('-') => {
                push_hex_escape(out, c as u32)
            }
            c if c == '-' || c == '_' || c.is_ascii_alphanumeric() || !c.is_ascii() => out.push(c),
            c => {
                out.push('\\');
                out.push(c);
            }
        }
        index += 1;
    }
}

/// Serializes the value of a hash token (`#id`). Unlike an identifier, a hash name may start
/// with a digit (`#00ff00`), so only the characters that would terminate the hash token are
/// escaped; leading digits stay intact.
fn push_serialized_hash_value(out: &mut String, value: &str) {
    for ch in value.chars() {
        match ch {
            '\0' => out.push('\u{FFFD}'),
            c if c.is_ascii_control() => push_hex_escape(out, c as u32),
            c if c == '-' || c == '_' || c.is_ascii_alphanumeric() || !c.is_ascii() => out.push(c),
            c => {
                out.push('\\');
                out.push(c);
            }
        }
    }
}

/// Writes `\XXXX ` (hex code point plus the terminating space) as CSSOM requires.
fn push_hex_escape(out: &mut String, code: u32) {
    out.push('\\');
    out.push_str(&format!("{code:X}"));
    out.push(' ');
}

/// Helper to serialize component values to a compact string.
pub fn serialize_component_values(values: &[ComponentValue]) -> String {
    use crate::token::CssToken;
    let mut out = String::new();
    for cv in values {
        match cv {
            ComponentValue::PreservedToken(tok) => match tok {
                CssToken::Ident(s) => {
                    push_serialized_ident(&mut out, s);
                }
                CssToken::Function(s) => {
                    push_serialized_ident(&mut out, s);
                }
                CssToken::AtKeyword(s) => {
                    // Preserve the at-keyword marker so nested at-rules (e.g. `@media` inside
                    // `@layer`) round-trip through `parse_stylesheet`.
                    out.push('@');
                    push_serialized_ident(&mut out, s);
                }
                CssToken::Hash { value, .. } => {
                    out.push('#');
                    push_serialized_hash_value(&mut out, value);
                }
                CssToken::String(s) => {
                    // The token value is already escape-decoded: re-escape it so the
                    // serialized form parses back to the same string (quotes, backslashes
                    // and control characters must not leak out of the string context).
                    out.push('"');
                    for ch in s.chars() {
                        match ch {
                            '\\' => out.push_str("\\\\"),
                            '"' => out.push_str("\\\""),
                            '\n' => out.push_str("\\A "),
                            '\r' => out.push_str("\\D "),
                            '\u{c}' => out.push_str("\\C "),
                            ch => out.push(ch),
                        }
                    }
                    out.push('"');
                }
                CssToken::BadString => out.push_str("\"\""),
                CssToken::Url(s) => {
                    out.push_str("url(");
                    out.push_str(s);
                    out.push(')');
                }
                CssToken::BadUrl => out.push_str("url()"),
                CssToken::Delim(c) => out.push(*c),
                CssToken::Number { value, .. } => {
                    out.push_str(&value.to_string());
                }
                CssToken::Percentage { value, .. } => {
                    out.push_str(&value.to_string());
                    out.push('%');
                }
                CssToken::Dimension { value, unit, .. } => {
                    out.push_str(&value.to_string());
                    push_serialized_ident(&mut out, unit);
                }
                CssToken::Whitespace => out.push(' '),
                CssToken::Cdo => out.push_str("<!--"),
                CssToken::Cdc => out.push_str("-->"),
                CssToken::Colon => out.push(':'),
                CssToken::Semicolon => out.push(';'),
                CssToken::Comma => out.push(','),
                CssToken::LeftBracket => out.push('['),
                CssToken::RightBracket => out.push(']'),
                CssToken::LeftParen => out.push('('),
                CssToken::RightParen => out.push(')'),
                CssToken::LeftBrace => out.push('{'),
                CssToken::RightBrace => out.push('}'),
                CssToken::UnicodeRange { start, end } => {
                    out.push_str(&format!("U+{start:X}-{end:X}"));
                }
                CssToken::Eof => {}
            },
            ComponentValue::Block(b) => {
                let (open, close) = match b.associated_token {
                    CssToken::LeftBracket => ('[', ']'),
                    CssToken::LeftParen => ('(', ')'),
                    _ => ('{', '}'),
                };
                out.push(open);
                out.push_str(&serialize_component_values(&b.values));
                out.push(close);
            }
            ComponentValue::Function(f) => {
                push_serialized_ident(&mut out, &f.name);
                out.push('(');
                out.push_str(&serialize_component_values(&f.values));
                out.push(')');
            }
        }
    }
    out.trim().to_string()
}

#[cfg(test)]
mod selector_escape_tests {
    use super::*;
    use crate::token::CssToken;

    fn ident(name: &str) -> ComponentValue {
        ComponentValue::PreservedToken(CssToken::Ident(name.to_string()))
    }

    #[test]
    fn escaped_identifiers_survive_reserialization() {
        assert_eq!(serialize_component_values(&[ident("md:flex")]), r"md\:flex");
        assert_eq!(serialize_component_values(&[ident("foo bar")]), r"foo\ bar");
        assert_eq!(
            serialize_component_values(&[ComponentValue::PreservedToken(CssToken::Hash {
                value: "a:b".into(),
                type_flag: crate::token::HashType::Id,
            })]),
            r"#a\:b"
        );
        // Re-tokenizing must recover the original decoded identifier.
        let reparsed = crate::tokenizer::tokenize(r"md\:flex");
        let idents: Vec<&str> = reparsed
            .iter()
            .filter_map(|token| match token {
                CssToken::Ident(value) => Some(value.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(idents, ["md:flex"]);
    }
}
