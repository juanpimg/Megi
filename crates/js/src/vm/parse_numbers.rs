//! ECMAScript numeric global parsers used by the native VM.

/// ECMAScript `parseInt` on a decoded string: radix 2..=36, optional sign and
/// `0x` prefix, digits consumed until the first invalid character (ES §18.2.5).
pub(super) fn global_parse_int(text: &str, radix: i32) -> f64 {
    let mut rest = text.trim_start();
    let negative = rest.starts_with('-');
    if negative || rest.starts_with('+') {
        rest = &rest[1..];
    }
    // ES §18.2.5: an absent/0 radix becomes 16 for a `0x` prefix, else 10.
    let radix = if radix == 0 {
        if rest.starts_with("0x") || rest.starts_with("0X") {
            16
        } else {
            10
        }
    } else {
        radix
    };
    if !(2..=36).contains(&radix) {
        return f64::NAN;
    }
    let base = radix as u32;
    if base == 16 && (rest.starts_with("0x") || rest.starts_with("0X")) {
        rest = &rest[2..];
    }
    let mut value = 0.0;
    let mut digits = 0;
    for ch in rest.chars() {
        match ch.to_digit(base) {
            Some(digit) => {
                value = value * f64::from(base) + f64::from(digit);
                digits += 1;
            }
            None => break,
        }
    }
    if digits == 0 {
        f64::NAN
    } else if negative {
        -value
    } else {
        value
    }
}

/// ECMAScript `parseFloat`: longest numeric prefix, including a decimal point,
/// exponent and `Infinity`; no digits means NaN (ES §18.2.4).
pub(super) fn global_parse_float(text: &str) -> f64 {
    let rest = text.trim_start();
    if let Some(tail) = rest.strip_prefix('-') {
        -global_parse_float_positive(tail)
    } else if let Some(tail) = rest.strip_prefix('+') {
        global_parse_float_positive(tail)
    } else {
        global_parse_float_positive(rest)
    }
}

pub(super) fn global_parse_float_positive(text: &str) -> f64 {
    if text.starts_with("Infinity") {
        return f64::INFINITY;
    }
    let bytes = text.as_bytes();
    let mut end = 0;
    while end < bytes.len() && bytes[end].is_ascii_digit() {
        end += 1;
    }
    if end < bytes.len() && bytes[end] == b'.' {
        end += 1;
        while end < bytes.len() && bytes[end].is_ascii_digit() {
            end += 1;
        }
    }
    if end > 0 && end < bytes.len() && matches!(bytes[end], b'e' | b'E') {
        let mark = end;
        end += 1;
        if end < bytes.len() && matches!(bytes[end], b'+' | b'-') {
            end += 1;
        }
        let exp_start = end;
        while end < bytes.len() && bytes[end].is_ascii_digit() {
            end += 1;
        }
        if end == exp_start {
            end = mark;
        }
    }
    if end == 0 {
        return f64::NAN;
    }
    match text[..end].parse::<f64>() {
        Ok(value) => value,
        Err(_) => f64::NAN,
    }
}
