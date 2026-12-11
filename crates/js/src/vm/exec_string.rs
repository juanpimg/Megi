//! `String.prototype` subset for the native VM (M-JS3).
//!
//! String values are interned `StrId`s, so these builtins read the text from
//! the arena and return new interned strings; `split` allocates one native
//! array via the existing heap API.

use super::Vm;
use super::token::VmError;
use super::value::Value;

fn utf16_len(text: &str) -> usize {
    text.encode_utf16().count()
}

/// Byte index of the char starting at or after code-unit `unit_index`
/// (clamped to `text.len()`).
fn byte_index_for_unit(text: &str, unit_index: usize) -> usize {
    let mut units = 0_usize;
    for (byte, ch) in text.char_indices() {
        if units >= unit_index {
            return byte;
        }
        units += ch.len_utf16();
    }
    text.len()
}

/// ECMA-262 §22.1.3.19/§22.1.3.20: invalid repeat counts throw RangeError.
fn throw_range(vm: &mut Vm, message: &str) -> Value {
    let message = Value::Str(vm.heap.intern(message));
    let error =
        super::exec_collections::error_builtin(92, Value::Undefined, &[message], &mut vm.heap);
    vm.last_error = Some(VmError::Thrown(error));
    Value::Undefined
}

pub(super) fn string_builtin(id: u16, this_val: Value, args: &[Value], vm: &mut Vm) -> Value {
    let heap = &mut vm.heap;
    let Value::Str(sid) = this_val else {
        return Value::Undefined;
    };
    let text = heap.get_str(sid);
    let units: Vec<u16> = heap.get_units(sid).to_vec();
    match id {
        // String.prototype.charAt
        20 => {
            let index = args.first().map_or(0, |v| v.to_i32(heap)).max(0) as usize;
            match units.get(index) {
                Some(&unit) => Value::Str(heap.intern_units(&[unit])),
                None => Value::Str(heap.intern("")),
            }
        }
        // String.prototype.slice: negative indices count from the end.
        21 => {
            let resolve = |value: i32| -> usize {
                if value < 0 {
                    (units.len() as i64 + i64::from(value)).max(0) as usize
                } else {
                    (value as usize).min(units.len())
                }
            };
            let start = resolve(args.first().map_or(0, |v| v.to_i32(heap)));
            let end = match args.get(1) {
                Some(v) => resolve(v.to_i32(heap)),
                None => units.len(),
            };
            Value::Str(heap.intern_units(&units[start..end.max(start)]))
        }
        // String.prototype.indexOf
        22 => {
            let needle = args.first().map_or_else(String::new, |v| v.format(heap));
            let from = args.get(1).map_or(0, |v| v.to_i32(heap).max(0) as usize);
            let from_byte = byte_index_for_unit(&text, from);
            if needle.is_empty() {
                return Value::Int(from.min(utf16_len(&text)) as i32);
            }
            match text[from_byte..].find(needle.as_str()) {
                Some(offset) => Value::Int(utf16_len(&text[..from_byte + offset]) as i32),
                None => Value::Int(-1),
            }
        }
        // String.prototype.toUpperCase / toLowerCase / trim
        23 => Value::Str(heap.intern(&text.to_uppercase())),
        24 => Value::Str(heap.intern(&text.to_lowercase())),
        25 => Value::Str(heap.intern(text.trim())),
        // String.prototype.includes
        26 => {
            let needle = args.first().map_or_else(String::new, |v| v.format(heap));
            Value::Bool(!needle.is_empty() && text.contains(&needle))
        }
        // String.prototype.split
        27 => {
            let separator = args.first().map_or_else(String::new, |v| v.format(heap));
            let parts: Vec<Value> = if separator.is_empty() {
                // ECMA-262 §22.1.3.20: empty separator splits into code
                // units (lone surrogate halves preserved via WTF-16).
                units
                    .iter()
                    .map(|&unit| Value::Str(heap.intern_units(&[unit])))
                    .collect()
            } else {
                text.split(separator.as_str())
                    .map(|part| Value::Str(heap.intern(part)))
                    .collect()
            };
            Value::Obj(heap.alloc_array(parts))
        }
        // String.prototype.charCodeAt
        40 => {
            let index = args.first().map_or(0, |v| v.to_i32(heap)).max(0) as usize;
            match units.get(index) {
                Some(unit) => Value::Int(i32::from(*unit)),
                None => Value::from_f64(f64::NAN),
            }
        }
        // String.prototype.substring: unlike slice, negative indices clamp to zero
        // and the endpoints are swapped when start > end.
        41 => {
            let len = units.len() as i32;
            let clamp = |v: i32| v.clamp(0, len);
            let start = clamp(args.first().map_or(0, |v| v.to_i32(heap)));
            let end = match args.get(1) {
                Some(v) => clamp(v.to_i32(heap)),
                None => len,
            };
            let (lo, hi) = (start.min(end) as usize, start.max(end) as usize);
            Value::Str(heap.intern_units(&units[lo..hi]))
        }
        // String.prototype.startsWith / endsWith
        42 => {
            let needle = args.first().map_or_else(String::new, |v| v.format(heap));
            Value::Bool(text.starts_with(&needle))
        }
        43 => {
            let needle = args.first().map_or_else(String::new, |v| v.format(heap));
            Value::Bool(text.ends_with(&needle))
        }
        // String.prototype.padStart
        44 => {
            let target = args.first().map_or(0, |v| v.to_i32(heap)).max(0) as usize;
            let pad = args
                .get(1)
                .map_or_else(|| " ".to_owned(), |v| v.format(heap));
            if pad.is_empty() || utf16_len(&text) >= target {
                return Value::Str(sid);
            }
            let mut out = String::new();
            let missing = target - utf16_len(&text);
            let pad_chars: Vec<char> = pad.chars().collect();
            for i in 0..missing {
                out.push(pad_chars[i % pad_chars.len()]);
            }
            out.push_str(&text);
            Value::Str(heap.intern(&out))
        }
        // String.prototype.replace with a string pattern and literal replacement.
        45 => {
            let needle = args.first().map_or_else(String::new, |v| v.format(heap));
            let replacement = args.get(1).map_or_else(String::new, |v| v.format(heap));
            if needle.is_empty() {
                return Value::Str(sid);
            }
            match text.find(&needle) {
                Some(offset) => {
                    let mut out = String::with_capacity(text.len() + replacement.len());
                    out.push_str(&text[..offset]);
                    out.push_str(&replacement);
                    out.push_str(&text[offset + needle.len()..]);
                    Value::Str(heap.intern(&out))
                }
                None => Value::Str(sid),
            }
        }
        // String.prototype.match (ECMA-262 §22.1.3.13): the argument is a
        // RegExp (or stringified pattern); returns null or a match array
        // carrying captures plus `index`/`input`.
        607 => {
            let pattern_units: Vec<u16> = match args.first().copied() {
                Some(Value::Obj(obj)) => match heap.find_prop_name(obj, "__pattern") {
                    Some(Value::Str(id)) => heap.get_units(id).to_vec(),
                    Some(other) => other.format(heap).encode_utf16().collect(),
                    None => Vec::new(),
                },
                Some(Value::Str(id)) => heap.get_units(id).to_vec(),
                Some(other) => other.format(heap).encode_utf16().collect(),
                None => Vec::new(),
            };
            let flags = match args.first().copied() {
                Some(Value::Obj(obj)) => heap
                    .find_prop_name(obj, "__flags")
                    .map_or_else(String::new, |v| v.format(heap)),
                _ => String::new(),
            };
            match super::exec_regexp::find(&pattern_units, &flags, &units, 0, flags.contains('y')) {
                None => Value::Null,
                Some(matched) => super::exec_regexp::match_array(heap, &units, &matched),
            }
        }
        // String.prototype.at (ECMA-262 §22.1.3.3): relative index over
        // code units; out of range is undefined.
        116 => {
            let raw = args.first().map_or(0.0, |v| v.to_f64(heap));
            let len = units.len() as i64;
            let mut index = if raw.is_nan() { 0 } else { raw.trunc() as i64 };
            if index < 0 {
                index += len;
            }
            if index < 0 || index >= len {
                Value::Undefined
            } else {
                let index = index as usize;
                let unit = units[index];
                let end = if (0xD800..0xDC00).contains(&unit)
                    && matches!(units.get(index + 1), Some(&low) if (0xDC00..0xE000).contains(&low))
                {
                    index + 2
                } else {
                    index + 1
                };
                Value::Str(heap.intern_units(&units[index..end]))
            }
        }
        // String.prototype.trimStart / trimEnd
        112 => Value::Str(heap.intern(text.trim_start())),
        113 => Value::Str(heap.intern(text.trim_end())),
        // String.prototype.repeat
        114 => {
            let raw = args.first().map_or(0.0, |v| v.to_f64(heap));
            let count = if raw.is_nan() { 0.0 } else { raw.trunc() };
            if count < 0.0 || (count.is_infinite() && !text.is_empty()) {
                return throw_range(vm, "Invalid count value");
            }
            if count.is_infinite() {
                return Value::Str(sid);
            }
            // Lengths are code units; cap the product so a hostile count
            // cannot allocate without bound (RangeError past the cap).
            if utf16_len(&text) as f64 * count > 1_000_000.0 {
                return throw_range(vm, "Invalid string length");
            }
            Value::Str(heap.intern(&text.repeat(count as usize)))
        }
        // String.prototype.padEnd
        115 => {
            let target = args.first().map_or(0, |v| v.to_i32(heap)).max(0) as usize;
            let pad = args
                .get(1)
                .map_or_else(|| " ".to_owned(), |v| v.format(heap));
            let len = utf16_len(&text);
            if pad.is_empty() || len >= target {
                return Value::Str(sid);
            }
            let mut out = text.to_owned();
            let pad_chars: Vec<char> = pad.chars().collect();
            for i in 0..(target - len) {
                out.push(pad_chars[i % pad_chars.len()]);
            }
            Value::Str(heap.intern(&out))
        }
        _ => Value::Undefined,
    }
}
