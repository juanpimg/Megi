//! Renaming of `function`-expression bindings that use contextual reserved words.
//!
//! Boa 0.22 rejects `function using(…)` / `function let(…)`, which ECMA-262 §14.1.2 allows
//! as function-expression names in sloppy code (#1969). Only the binding name of such
//! function expressions is rewritten; jQuery UI depends on the rewrite.

fn needs_sanitization(source: &str) -> bool {
    source.contains("function") && (source.contains("using") || source.contains("let"))
}

/// Zero-copy fast path for owned script sources: avoids allocating/scanning when absent.
pub(crate) fn sanitize_reserved_function_names_owned(source: String) -> String {
    if !needs_sanitization(&source) {
        return source;
    }
    sanitize_reserved_function_names(&source)
}

/// Boa 0.22 rejects `function using(...)` / `function let(...)` (contextual reserved words)
/// even though ECMA-262 allows them as function-expression names in sloppy code (#1969).
/// Rename only the binding name of such function expressions; jQuery UI relies on this.
pub(crate) fn sanitize_reserved_function_names(source: &str) -> String {
    if !needs_sanitization(source) {
        return source.to_owned();
    }
    let bytes = source.as_bytes();
    let len = bytes.len();
    let mut out = String::with_capacity(len);
    let mut index = 0;
    while index < len {
        match bytes[index] {
            quote @ (b'"' | b'\'') => index = copy_quoted(source, index, quote, &mut out),
            b'`' => index = copy_template(source, index, &mut out),
            b'/' if bytes.get(index + 1) == Some(&b'/') => {
                let start = index;
                index += 2;
                while index < len && bytes[index] != b'\n' {
                    index += 1;
                }
                out.push_str(&source[start..index]);
            }
            b'/' if bytes.get(index + 1) == Some(&b'*') => {
                let start = index;
                index += 2;
                while index + 1 < len && !(bytes[index] == b'*' && bytes[index + 1] == b'/') {
                    index += 1;
                }
                index = (index + 2).min(len);
                out.push_str(&source[start..index]);
            }
            _ => {
                if keyword_at(source, index, "function")
                    && let Some((name_start, name_end, paren)) =
                        reserved_function_call(source, index + "function".len())
                {
                    out.push_str(&source[index..name_start]);
                    out.push_str("__megi_");
                    out.push_str(&source[name_start..name_end]);
                    out.push_str(&source[name_end..paren]);
                    out.push('(');
                    index = paren + 1;
                    continue;
                }
                let character = source[index..].chars().next().unwrap_or_default();
                out.push(character);
                index += character.len_utf8();
            }
        }
    }
    out
}

/// True when `word` starts at `index` and is not part of a larger identifier.
fn keyword_at(source: &str, index: usize, word: &str) -> bool {
    let bytes = source.as_bytes();
    if !source[index..].starts_with(word) {
        return false;
    }
    let before_ok = index == 0 || !is_identifier_continue(bytes[index - 1]);
    let after = index + word.len();
    let after_ok = bytes
        .get(after)
        .is_none_or(|byte| !is_identifier_continue(*byte));
    before_ok && after_ok
}

fn is_identifier_continue(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'_' || byte == b'$'
}

/// Matches `function <name> (` where `<name>` is a contextual reserved word.
/// Returns `(name_start, name_end, paren_index)`.
fn reserved_function_call(source: &str, mut index: usize) -> Option<(usize, usize, usize)> {
    let bytes = source.as_bytes();
    while index < bytes.len() && bytes[index].is_ascii_whitespace() {
        index += 1;
    }
    let name_start = index;
    while index < bytes.len() && is_identifier_continue(bytes[index]) {
        index += 1;
    }
    if !matches!(&source[name_start..index], "using" | "let") {
        return None;
    }
    let name_end = index;
    while index < bytes.len() && bytes[index].is_ascii_whitespace() {
        index += 1;
    }
    (bytes.get(index) == Some(&b'(')).then_some((name_start, name_end, index))
}

fn copy_quoted(source: &str, start: usize, quote: u8, out: &mut String) -> usize {
    let mut index = start;
    let quote = quote as char;
    out.push(quote);
    index += 1;
    while index < source.len() {
        let character = source[index..].chars().next().unwrap_or_default();
        if character == '\\' {
            let end = (index + 2).min(source.len());
            out.push_str(&source[index..end]);
            index = end;
            continue;
        }
        out.push(character);
        index += character.len_utf8();
        if character == quote {
            break;
        }
    }
    index
}

fn copy_template(source: &str, start: usize, out: &mut String) -> usize {
    let mut index = start;
    out.push('`');
    index += 1;
    while index < source.len() {
        let character = source[index..].chars().next().unwrap_or_default();
        if character == '\\' {
            let end = (index + 2).min(source.len());
            out.push_str(&source[index..end]);
            index = end;
            continue;
        }
        out.push(character);
        index += character.len_utf8();
        if character == '`' {
            break;
        }
    }
    index
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fast_path_preserves_ordinary_js_and_rewrites_contextual_names() {
        let plain = "function init(x) { return x + 1; }".to_owned();
        let ptr_before = plain.as_ptr();
        let out_plain = sanitize_reserved_function_names_owned(plain);
        assert_eq!(out_plain.as_ptr(), ptr_before);

        let rewritten =
            sanitize_reserved_function_names_owned("var f = function using(){};".to_owned());
        assert_eq!(rewritten, "var f = function __megi_using(){};");
    }
}
