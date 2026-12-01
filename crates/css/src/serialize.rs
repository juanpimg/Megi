//! Serialization of component values back to CSS text (CSS Syntax Level 3 §9).
//!
//! The cascade re-serializes two things on the stylesheet hot path: every declaration's value
//! (`Declaration::raw_value`, used for cascade keys and comparisons) and every style rule's
//! prelude (which is re-parsed as selectors). On a 2.5 MB sheet that is tens of thousands of
//! calls, so the implementation writes into a single reserved buffer, formats numbers straight
//! into it (`write!` instead of `value.to_string()`), copies plain identifiers verbatim, and
//! trims in place. The output is byte-identical to the previous recursive version except that
//! only CSS whitespace is trimmed (§3.3: U+00A0 is content, not whitespace).

use std::fmt::Write as _;

use crate::component_value::ComponentValue;

/// Serializes an identifier so that re-tokenizing the output yields the same decoded value
/// (CSSOM "serialize an identifier"). The cascade re-serializes style-rule preludes and
/// re-parses the resulting text as selectors, so an author's escapes (`.md\:flex`) must
/// survive that round-trip; without them the identifier decays into a different token run.
fn push_serialized_ident(out: &mut String, ident: &str) {
    if is_plain_ident(ident) {
        out.push_str(ident);
        return;
    }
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
    let _ = write!(out, "{code:X}");
    out.push(' ');
}

/// CSS Syntax Level 3 §3.3: whitespace is U+0009, U+000A, U+000C, U+000D and U+0020 only.
///
/// `str::trim` also strips U+00A0 and other Unicode spaces, which are *content* in CSS: a value
/// such as `a\u{a0}` must keep its trailing byte.
fn is_css_whitespace(byte: u8) -> bool {
    matches!(byte, b' ' | b'\t' | b'\n' | b'\r' | 0x0c)
}

/// Returns `true` when `ident` is already a valid CSS identifier, so it needs no escaping.
///
/// Escaping is only required for characters that would terminate or change the token (CSS
/// Syntax Level 3 §9); a plain identifier can therefore be copied straight into the buffer,
/// which is the overwhelmingly common case in author stylesheets.
fn is_plain_ident(ident: &str) -> bool {
    let bytes = ident.as_bytes();
    if bytes.len() < 2 {
        return false;
    }
    let body = if bytes[0] == b'-' { &bytes[1..] } else { bytes };
    let Some(&first) = body.first() else {
        return false;
    };
    // A leading digit (also after a `-`) would start a number token instead of an identifier.
    if !(first.is_ascii_alphabetic() || first == b'_') {
        return false;
    }
    body.iter()
        .all(|&byte| byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_')
}

/// Helper to serialize component values to a compact string.
///
/// The buffer is built once and trimmed in place: the previous version allocated a temporary
/// `String` per nested block/function plus a second allocation for `trim().to_string()`, which
/// dominated `Declaration::new` (every declaration serializes its raw value) and the per-rule
/// selector prelude on large stylesheets.
pub fn serialize_component_values(values: &[ComponentValue]) -> String {
    // A rough capacity estimate: most component values serialize to a handful of bytes, and
    // over-reserving a little is far cheaper than the reallocation chain it avoids.
    let mut out = String::with_capacity(values.len().saturating_mul(8));
    serialize_into(&mut out, values);
    let bytes = out.as_bytes();
    let start = bytes
        .iter()
        .position(|&byte| !is_css_whitespace(byte))
        .unwrap_or(bytes.len());
    let end = bytes
        .iter()
        .rposition(|&byte| !is_css_whitespace(byte))
        .map_or(start, |end| end + 1);
    if end <= start {
        out.clear();
        return out;
    }
    out.truncate(end);
    if start > 0 {
        out.drain(..start);
    }
    out
}

/// Appends the serialization of `values` to `out` (no intermediate buffers).
fn serialize_into(out: &mut String, values: &[ComponentValue]) {
    use crate::token::CssToken;
    for cv in values {
        match cv {
            ComponentValue::PreservedToken(tok) => match tok {
                CssToken::Ident(s) => {
                    push_serialized_ident(out, s);
                }
                CssToken::Function(s) => {
                    push_serialized_ident(out, s);
                }
                CssToken::AtKeyword(s) => {
                    // Preserve the at-keyword marker so nested at-rules (e.g. `@media` inside
                    // `@layer`) round-trip through `parse_stylesheet`.
                    out.push('@');
                    push_serialized_ident(out, s);
                }
                CssToken::Hash { value, .. } => {
                    out.push('#');
                    push_serialized_hash_value(out, value);
                }
                CssToken::String(s) => {
                    // The token value is already escape-decoded: re-escape it so the
                    // serialized form parses back to the same string (quotes, backslashes
                    // and control characters must not leak out of the string context).
                    out.push('"');
                    // Copy straight through when nothing needs escaping (the common case).
                    if !s
                        .bytes()
                        .any(|byte| matches!(byte, b'\\' | b'"' | b'\n' | b'\r' | 0x0c))
                    {
                        out.push_str(s);
                        out.push('"');
                        continue;
                    }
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
                // `write!` formats straight into the buffer: `value.to_string()` allocated a
                // temporary `String` for every number, percentage and dimension.
                CssToken::Number { value, .. } => {
                    let _ = write!(out, "{value}");
                }
                CssToken::Percentage { value, .. } => {
                    let _ = write!(out, "{value}%");
                }
                CssToken::Dimension { value, unit, .. } => {
                    let _ = write!(out, "{value}");
                    push_serialized_ident(out, unit);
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
                    let _ = write!(out, "U+{start:X}-{end:X}");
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
                serialize_into(out, &b.values);
                out.push(close);
            }
            ComponentValue::Function(f) => {
                push_serialized_ident(out, &f.name);
                out.push('(');
                serialize_into(out, &f.values);
                out.push(')');
            }
        }
    }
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
