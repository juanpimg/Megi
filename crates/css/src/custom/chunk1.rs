use super::*;

pub const MAX_SUBSTITUTION_DEPTH: usize = 32;

pub const MAX_SUBSTITUTION_BYTES: usize = 1024 * 1024;

pub const MAX_CUSTOM_PROPERTIES: usize = 256;

pub(crate) type ResolvedDeclarations = (
    Vec<(String, Declaration)>,
    Option<Arc<HashMap<String, String>>>,
);

pub(crate) fn contains_var(value: &str) -> bool {
    let bytes = value.as_bytes();
    if bytes.len() < 4 {
        return false;
    }
    bytes
        .windows(4)
        .any(|window| window[..3].eq_ignore_ascii_case(b"var") && window[3] == b'(')
}

pub(crate) fn needs_resolution(cascaded: &HashMap<String, &Declaration>) -> bool {
    cascaded.keys().any(|name| name.starts_with("--"))
        || cascaded
            .values()
            .any(|declaration| contains_var(&declaration.raw_value))
}

pub fn expand_variables(value: &str, custom: &HashMap<String, String>) -> Option<String> {
    let mut visiting = HashSet::new();
    let mut budget = value
        .len()
        .saturating_mul(64)
        .clamp(4096, MAX_SUBSTITUTION_BYTES);
    expand_inner(value, custom, 0, &mut visiting, &mut budget)
}

pub(crate) fn spend(budget: &mut usize, bytes: usize) -> bool {
    if bytes > *budget {
        return false;
    }
    *budget -= bytes;
    true
}

/// Returns the byte index of the next `var(` function token outside strings and comments.
///
/// The scan is token-aware: `"var(--x)"` inside a string and `myvar(--x)` (a different
/// function) are not substitutions (CSS Syntax: strings are opaque and function names are
/// whole idents).
pub(crate) fn next_var_function(value: &str, from: usize) -> Option<usize> {
    let bytes = value.as_bytes();
    let mut index = from;
    let mut quote: Option<u8> = None;
    while index < bytes.len() {
        let byte = bytes[index];
        match quote {
            Some(active) => {
                if byte == b'\\' {
                    index += 2;
                    continue;
                }
                if byte == active {
                    quote = None;
                }
                index += 1;
            }
            None => {
                if byte == b'\'' || byte == b'"' {
                    quote = Some(byte);
                    index += 1;
                    continue;
                }
                if bytes[index..].starts_with(b"/*") {
                    let offset = value[index + 2..].find("*/")?;
                    index += 2 + offset + 2;
                    continue;
                }
                if is_ident_byte(byte) {
                    let start = index;
                    while index < bytes.len() && is_ident_byte(bytes[index]) {
                        // Consume continuation bytes of a multi-byte UTF-8 sequence
                        // so the slice stays on char boundaries.
                        if bytes[index] >= 0xC0 {
                            index += 1;
                            while index < bytes.len() && (bytes[index] & 0xC0) == 0x80 {
                                index += 1;
                            }
                        } else {
                            index += 1;
                        }
                    }
                    let name = &value[start..index];
                    if bytes.get(index) == Some(&b'(') {
                        if name.eq_ignore_ascii_case("url") {
                            // A URL token swallows its body: `url(var(--x))` is one token.
                            index = skip_function(value, index)?;
                            continue;
                        }
                        if name.eq_ignore_ascii_case("var")
                            && (start == 0 || !is_ident_byte(bytes[start - 1]))
                        {
                            return Some(start);
                        }
                    }
                    continue;
                }
                if byte == b'#' || byte == b'@' {
                    index += 1;
                    while index < bytes.len() && is_ident_byte(bytes[index]) {
                        if bytes[index] >= 0xC0 {
                            index += 1;
                            while index < bytes.len() && (bytes[index] & 0xC0) == 0x80 {
                                index += 1;
                            }
                        } else {
                            index += 1;
                        }
                    }
                    continue;
                }
                index += 1;
            }
        }
    }
    None
}

/// Whether `byte` can be part of a CSS identifier (so `myvar(` is not `var(`).
pub(crate) fn is_ident_byte(byte: u8) -> bool {
    // Accept ASCII ident chars and any byte that is part of a valid UTF-8
    // sequence (lead or continuation). This keeps byte-level scanning safe
    // while still rejecting pure ASCII punctuation.
    byte.is_ascii_alphanumeric() || byte == b'_' || byte == b'-' || byte >= 0x80
}

pub(crate) fn skip_function(value: &str, open: usize) -> Option<usize> {
    let bytes = value.as_bytes();
    let mut index = open + 1;
    let mut depth = 1usize;
    let mut quote: Option<u8> = None;
    while index < bytes.len() {
        let byte = bytes[index];
        match quote {
            Some(active) => {
                if byte == b'\\' {
                    index += 2;
                    continue;
                }
                if byte == active {
                    quote = None;
                }
                index += 1;
            }
            None => match byte {
                b'\'' | b'"' => {
                    quote = Some(byte);
                    index += 1;
                }
                b'(' => {
                    depth += 1;
                    index += 1;
                }
                b')' => {
                    depth -= 1;
                    index += 1;
                    if depth == 0 {
                        return Some(index);
                    }
                }
                _ => index += 1,
            },
        }
    }
    None
}

pub(crate) fn expand_inner(
    value: &str,
    custom: &HashMap<String, String>,
    depth: usize,
    visiting: &mut HashSet<String>,
    budget: &mut usize,
) -> Option<String> {
    if depth > MAX_SUBSTITUTION_DEPTH {
        return None;
    }

    if !spend(budget, 1) {
        return None;
    }
    let mut out = String::with_capacity(value.len());
    let mut index = 0usize;
    while index < value.len() {
        if let Some(start) = next_var_function(value, index) {
            let literal = &value[index..start];
            if !spend(budget, literal.len()) {
                return None;
            }
            out.push_str(literal);
            if out.len() > MAX_SUBSTITUTION_BYTES {
                return None;
            }

            let mut cursor = start + 4;
            let mut depth_parens = 0usize;
            let mut quote: Option<char> = None;
            // A backslash consumes the next code point (CSS Syntax 3 §4.3.7), so an escaped
            // quote or parenthesis must not change the state (#684).
            let mut escaped = false;
            let mut end = None;
            for (offset, ch) in value[cursor..].char_indices() {
                if escaped {
                    escaped = false;
                    continue;
                }
                match quote {
                    Some(active) => {
                        if ch == '\\' {
                            escaped = true;
                        } else if ch == active {
                            quote = None;
                        }
                    }
                    None => match ch {
                        '\\' => escaped = true,
                        '\'' | '"' => quote = Some(ch),
                        '(' => depth_parens += 1,
                        ')' if depth_parens == 0 => {
                            end = Some(cursor + offset);
                            break;
                        }
                        ')' => depth_parens -= 1,
                        _ => {}
                    },
                }
            }
            let end = end?;
            let inner = &value[cursor..end];
            let (name, fallback) = split_first_comma(inner);
            let name = name.trim();
            let substituted = if name.starts_with("--") && !name.is_empty() {
                if let Some(raw) = custom.get(name) {
                    if visiting.contains(name) {
                        fallback.as_deref().and_then(|fallback| {
                            expand_inner(fallback, custom, depth + 1, visiting, budget)
                        })
                    } else {
                        visiting.insert(name.to_string());
                        let result = expand_inner(raw, custom, depth + 1, visiting, budget);
                        visiting.remove(name);
                        result.or_else(|| {
                            fallback.as_deref().and_then(|fallback| {
                                expand_inner(fallback, custom, depth + 1, visiting, budget)
                            })
                        })
                    }
                } else {
                    fallback.as_deref().and_then(|fallback| {
                        expand_inner(fallback, custom, depth + 1, visiting, budget)
                    })
                }
            } else {
                None
            };
            let substituted = substituted?;

            out.push_str(&substituted);
            if out.len() > MAX_SUBSTITUTION_BYTES {
                return None;
            }
            index = end + 1;
            cursor = index;
            let _ = cursor;
        } else {
            let tail = &value[index..];
            if !spend(budget, tail.len()) {
                return None;
            }
            out.push_str(tail);
            if out.len() > MAX_SUBSTITUTION_BYTES {
                return None;
            }
            break;
        }
    }
    Some(out)
}

pub(crate) fn split_first_comma(inner: &str) -> (String, Option<String>) {
    let mut depth = 0usize;
    let mut quote: Option<char> = None;
    let mut escaped = false;
    for (offset, ch) in inner.char_indices() {
        if escaped {
            escaped = false;
            continue;
        }
        match quote {
            Some(active) => {
                if ch == '\\' {
                    escaped = true;
                } else if ch == active {
                    quote = None;
                }
            }
            None => match ch {
                '\\' => escaped = true,
                '\'' | '"' => quote = Some(ch),
                '(' => depth += 1,
                ')' => depth = depth.saturating_sub(1),
                ',' if depth == 0 => {
                    return (
                        inner[..offset].to_string(),
                        Some(inner[offset + 1..].to_string()),
                    );
                }
                _ => {}
            },
        }
    }
    (inner.to_string(), None)
}

pub(crate) fn normalize_custom_value(value: &str) -> Option<String> {
    let trimmed = value.trim();
    if trimmed.eq_ignore_ascii_case("initial")
        || trimmed.eq_ignore_ascii_case("unset")
        || trimmed.eq_ignore_ascii_case("inherit")
    {
        None
    } else {
        Some(trimmed.to_string())
    }
}
