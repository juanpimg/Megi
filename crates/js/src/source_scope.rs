//! Top-level declarations of a classic script.
//!
//! ECMAScript keeps `class`, `let`, `const` and `function` script bindings in the
//! global *declarative* record, not on the global object (ECMA-262 §9.1.1.4,
//! §16.1.7). Boa 0.22 nevertheless compiles an identifier it cannot resolve at
//! compile time into a global-object-only lookup, so code compiled *before* the
//! declaration (a callback created by an earlier script, the usual bundle pattern
//! `$(document).ready(() => new CartModel)`) reads `undefined` where a
//! spec-compliant engine reads the binding.
//!
//! This module answers "which names will this script bind globally", so the
//! runtime can mirror those names onto the global object. It is a deliberately
//! shallow scan: it tracks brace depth and skips literals and comments (the same
//! rules as [`crate::source_preprocess`]), so a declaration nested in a block or
//! inside a string is never reported. Destructuring declarators
//! (`const { a, b } = source`) are not reported; those bindings cannot be reached
//! by the mirroring step and are skipped instead of guessed.

/// Returns the top-level `class`, `let`, `const` and `function` names of `source`.
pub(crate) fn declared_globals(source: &str) -> Vec<String> {
    if !source.contains("class")
        && !source.contains("let")
        && !source.contains("const")
        && !source.contains("function")
    {
        return Vec::new();
    }
    let bytes = source.as_bytes();
    let mut names: Vec<String> = Vec::new();
    let mut depth = 0usize;
    let mut index = 0usize;
    // `Some(true)` right after a declaration keyword at top level; `Some(false)`
    // after `function*`, which still expects a name.
    let mut expect_name = false;
    let mut after_dot = false;
    while index < bytes.len() {
        let b = bytes[index];
        if b < 0x80 {
            let next = index + 1;
            match b {
                b'/' if bytes.get(next) == Some(&b'/') => {
                    index = skip_line_comment(source, index);
                }
                b'/' if bytes.get(next) == Some(&b'*') => {
                    index = skip_block_comment(source, index);
                }
                b'"' | b'\'' => index = skip_quoted(source, index, b as char),
                b'`' => index = skip_template(source, index),
                b'{' => {
                    depth += 1;
                    expect_name = false;
                    index = next;
                }
                b'}' => {
                    depth = depth.saturating_sub(1);
                    expect_name = false;
                    index = next;
                }
                b'.' => {
                    after_dot = true;
                    index = next;
                }
                b' ' | b'\t' | b'\n' | b'\r' | b'\x0B' | b'\x0C' => index = next,
                b'a'..=b'z' | b'A'..=b'Z' | b'_' | b'$' => {
                    let mut end = next;
                    while end < bytes.len()
                        && (bytes[end].is_ascii_alphanumeric()
                            || bytes[end] == b'_'
                            || bytes[end] == b'$')
                    {
                        end += 1;
                    }
                    if end < bytes.len() && bytes[end] >= 0x80 {
                        end = identifier_end(source, index);
                    }
                    let word = &source[index..end];
                    if depth == 0 && !after_dot {
                        if matches!(word, "class" | "let" | "const" | "function") {
                            expect_name = true;
                        } else if expect_name && !is_reserved(word) {
                            names.push(word.to_owned());
                            expect_name = false;
                        } else {
                            expect_name = false;
                        }
                    } else {
                        expect_name = false;
                    }
                    after_dot = false;
                    index = end.max(next);
                }
                b'*' if expect_name => index = next,
                _ => {
                    expect_name = false;
                    after_dot = false;
                    index = next;
                }
            }
            continue;
        }
        let character = source[index..].chars().next().unwrap_or('\0');
        let next = index + character.len_utf8();
        if is_identifier_start(character) {
            let end = identifier_end(source, index);
            let word = &source[index..end];
            if depth == 0 && !after_dot && expect_name && !is_reserved(word) {
                names.push(word.to_owned());
            }
            expect_name = false;
            after_dot = false;
            index = end.max(next);
        } else {
            expect_name = false;
            after_dot = false;
            index = next;
        }
    }
    names.sort_unstable();
    names.dedup();
    names
}

/// `IdentifierStart` (ECMA-262 §12.7) as far as a shallow scan needs it.
///
/// The predicate must be *decidable*: an earlier version also accepted any
/// non-ASCII character, while [`identifier_end`] only consumed alphanumeric
/// ones, so a stray `·` or `«` in a bundle matched the "identifier" arm,
/// produced an empty word, and moved the cursor zero bytes — an infinite loop
/// that hung `es.wikipedia.org` past the 600 s harness timeout.
fn is_identifier_start(character: char) -> bool {
    character == '_' || character == '$' || character.is_alphabetic()
}

/// `IdentifierPart` (ECMA-262 §12.7); always consumes at least one character.
fn identifier_end(source: &str, start: usize) -> usize {
    let mut index = start;
    while index < source.len() {
        let character = source[index..].chars().next().unwrap_or('\0');
        if character == '_' || character == '$' || character.is_alphanumeric() {
            index += character.len_utf8();
        } else {
            break;
        }
    }
    index
}

fn is_reserved(word: &str) -> bool {
    matches!(
        word,
        "if" | "for"
            | "while"
            | "do"
            | "switch"
            | "return"
            | "typeof"
            | "new"
            | "delete"
            | "void"
            | "in"
            | "of"
            | "instanceof"
            | "yield"
            | "await"
            | "case"
            | "default"
            | "else"
            | "try"
            | "catch"
            | "finally"
            | "throw"
            | "this"
            | "super"
            | "null"
            | "true"
            | "false"
            | "async"
            | "extends"
    )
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
    match source[start + 2..].find("*/") {
        Some(offset) => start + 2 + offset + 2,
        None => source.len(),
    }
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

/// Skips a template literal, including `${ … }` expressions and nested templates.
fn skip_template(source: &str, start: usize) -> usize {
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
                index = skip_braced_expression(source, index + 2);
            }
            _ => index += character.len_utf8(),
        }
    }
    source.len()
}

fn skip_braced_expression(source: &str, mut index: usize) -> usize {
    let mut depth = 0usize;
    while index < source.len() {
        let character = source[index..].chars().next().unwrap_or('\0');
        let next = index + character.len_utf8();
        match character {
            '`' => index = skip_template(source, index),
            '"' | '\'' => index = skip_quoted(source, index, character),
            '/' if source[next..].starts_with('/') => index = skip_line_comment(source, index),
            '/' if source[next..].starts_with('*') => index = skip_block_comment(source, index),
            '{' => {
                depth += 1;
                index = next;
            }
            '}' if depth == 0 => return next,
            '}' => {
                depth -= 1;
                index = next;
            }
            _ => index = next,
        }
    }
    source.len()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reports_each_top_level_declaration_kind() {
        let names = declared_globals(
            "class CartModel extends EventTarget{}\nlet counter = 0;\nconst helper = () => 1;\nfunction boot(){}",
        );
        assert_eq!(names, ["CartModel", "boot", "counter", "helper"]);
    }

    #[test]
    fn ignores_nested_declarations_literals_and_comments() {
        let source = "function outer(){ let hidden = 1; class Inner{} }\n\
             const text = 'class NotReal{}';\n// let commented = 1;\n/* const blocked = 2; */\n\
             const template = `let templated = 1 ${ `class Nested` }`;\nclass Visible{}";
        assert_eq!(
            declared_globals(source),
            ["Visible", "outer", "template", "text"]
        );
    }

    #[test]
    fn ignores_property_access_and_generator_star() {
        assert_eq!(
            declared_globals("obj.let = 1; obj.class = 2;"),
            Vec::<String>::new()
        );
        assert_eq!(declared_globals("function* gen(){}"), ["gen"]);
    }

    #[test]
    fn does_not_report_anonymous_class_expressions() {
        assert_eq!(declared_globals("const Factory = class {};"), ["Factory"]);
    }

    #[test]
    fn non_ascii_punctuation_between_declarations_terminates() {
        // `·`, `«` and `»` are alphabetic-neighbours but not identifier parts; the
        // scanner used to stop advancing on them and hang the whole render.
        let source = "const a = 1; · «b» — const c = 2;";
        assert_eq!(declared_globals(source), ["a", "c"]);
    }
}
