//! Source normalization for Boa 0.22 parser gaps.
//!
//! Boa 0.22 rejects a comma that starts a line inside a declarator list
//! (`const a = 1\n, b = 2`), although ECMA-262 ASI never inserts a semicolon before a
//! comma. Real bundles (the lit `baseline-status` plugin, BBC's bootstrap) hit this, so
//! the engine moves such commas to the end of the previous code line before parsing.
//!
//! The rewrite preserves all line terminators (so reported line numbers stay stable) and
//! never touches string literals, template literals or comments.

use std::borrow::Cow;

/// Fast byte pre-check: true only if any line break is followed by whitespace and `,`.
fn has_line_leading_comma(source: &str) -> bool {
    let bytes = source.as_bytes();
    let len = bytes.len();
    let mut i = 0;
    while i < len {
        let mut after_break = match bytes[i] {
            b'\n' | b'\r' => i + 1,
            0xE2 if bytes.get(i + 1) == Some(&0x80)
                && matches!(bytes.get(i + 2), Some(&0xA8 | &0xA9)) =>
            {
                i + 3
            }
            _ => {
                i += 1;
                continue;
            }
        };
        while after_break < len
            && matches!(
                bytes[after_break],
                b' ' | b'\t' | b'\x0B' | b'\x0C' | b'\r' | b'\n'
            )
        {
            after_break += 1;
        }
        if bytes.get(after_break) == Some(&b',') {
            return true;
        }
        i = after_break;
    }
    false
}

/// Rewrites line-leading commas inside a declarator list.
pub(crate) fn normalize_script(source: &str) -> Cow<'_, str> {
    if !has_line_leading_comma(source) {
        return Cow::Borrowed(source);
    }
    let mut out = String::with_capacity(source.len());
    let mut index = 0;
    let mut at_line_start = true;
    let mut last_code_end = 0usize;
    let mut changed = false;
    while index < source.len() {
        let (character, next) = match source[index..].chars().next() {
            Some(character) => (character, index + character.len_utf8()),
            None => break,
        };
        match character {
            '\n' | '\r' | '\u{2028}' | '\u{2029}' => {
                if character == '\r' && source[next..].starts_with('\n') {
                    out.push_str("\r\n");
                    index = next + 1;
                } else {
                    out.push(character);
                    index = next;
                }
                at_line_start = true;
            }
            '/' if source[next..].starts_with('/') => {
                let end = skip_line_comment(source, index);
                out.push_str(&source[index..end]);
                index = end;
            }
            '/' if source[next..].starts_with('*') => {
                let end = skip_block_comment(source, index);
                out.push_str(&source[index..end]);
                index = end;
            }
            '"' | '\'' => {
                let end = skip_quoted(source, index, character);
                out.push_str(&source[index..end]);
                index = end;
                at_line_start = false;
                last_code_end = out.len();
            }
            '`' => {
                let end = skip_template(source, index);
                out.push_str(&source[index..end]);
                index = end;
                at_line_start = false;
                last_code_end = out.len();
            }
            ',' if at_line_start => {
                if last_code_end == 0 {
                    // Nothing to continue (e.g. a comma at the very start): leave it.
                    out.push(',');
                } else {
                    out.insert(last_code_end, ',');
                    last_code_end += 1;
                    changed = true;
                }
                at_line_start = false;
                index = next;
            }
            character if character.is_whitespace() => {
                out.push(character);
                index = next;
            }
            _ => {
                out.push(character);
                index = next;
                at_line_start = false;
                last_code_end = out.len();
            }
        }
    }
    if changed {
        Cow::Owned(out)
    } else {
        Cow::Borrowed(source)
    }
}

fn skip_line_comment(source: &str, start: usize) -> usize {
    let mut index = start + 2;
    while index < source.len() {
        let character = source[index..].chars().next().unwrap_or('\0');
        if matches!(character, '\n' | '\r' | '\u{2028}' | '\u{2029}') {
            break;
        }
        index += character.len_utf8();
    }
    index
}

fn skip_block_comment(source: &str, start: usize) -> usize {
    let mut index = start + 2;
    while index < source.len() {
        if source[index..].starts_with("*/") {
            return index + 2;
        }
        let character = source[index..].chars().next().unwrap_or('\0');
        index += character.len_utf8();
    }
    source.len()
}

fn skip_quoted(source: &str, start: usize, quote: char) -> usize {
    let mut index = start + quote.len_utf8();
    while index < source.len() {
        let character = source[index..].chars().next().unwrap_or('\0');
        if character == '\\' {
            let escaped = source[index + 1..].chars().next().unwrap_or('\0');
            index += 1 + escaped.len_utf8();
            continue;
        }
        index += character.len_utf8();
        if character == quote {
            break;
        }
    }
    index
}

/// Skips a template literal, including `${ ... }` expressions and nested templates.
fn skip_template(source: &str, start: usize) -> usize {
    fn skip_expression(source: &str, mut index: usize, depth: usize) -> usize {
        while index < source.len() {
            let character = source[index..].chars().next().unwrap_or('\0');
            match character {
                '`' => index = skip_template(source, index),
                '"' | '\'' => index = skip_quoted(source, index, character),
                '/' if source[index + 1..].starts_with('/') => {
                    index = skip_line_comment(source, index)
                }
                '/' if source[index + 1..].starts_with('*') => {
                    index = skip_block_comment(source, index)
                }
                '{' => index = skip_expression(source, index + 1, depth + 1),
                '}' if depth == 0 => return index + 1,
                '}' => index = skip_expression(source, index + 1, depth - 1),
                _ => index += character.len_utf8(),
            }
        }
        source.len()
    }
    let mut index = start + 1;
    while index < source.len() {
        let character = source[index..].chars().next().unwrap_or('\0');
        match character {
            '\\' => {
                let escaped = source[index + 1..].chars().next().unwrap_or('\0');
                index += 1 + escaped.len_utf8();
            }
            '`' => return index + 1,
            '$' if source[index + 1..].starts_with('{') => {
                index = skip_expression(source, index + 2, 0);
            }
            _ => index += character.len_utf8(),
        }
    }
    source.len()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn moves_a_leading_comma_to_the_previous_line() {
        assert_eq!(normalize_script("const a=1\n,b=2"), "const a=1,\nb=2");
        assert_eq!(normalize_script("const a=1\n  , b=2"), "const a=1,\n   b=2");
    }

    #[test]
    fn places_the_comma_before_a_trailing_line_comment() {
        assert_eq!(
            normalize_script("const a=1 // note\n,b=2"),
            "const a=1, // note\nb=2"
        );
    }

    #[test]
    fn leaves_strings_templates_and_comments_untouched() {
        for source in [
            "var s = 'x\\n,y';",
            "var s = \"x\\n,y\";",
            "var t = `x\n,y`;",
            "var t = `a${x\n,y}b`;",
            "/* x\n,y */",
            "// x\n,y",
        ] {
            assert_eq!(normalize_script(source), source, "{source:?}");
        }
    }
}
