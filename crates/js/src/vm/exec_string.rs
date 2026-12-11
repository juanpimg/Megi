//! `String.prototype` subset for the native VM (M-JS3).
//!
//! String values are interned `StrId`s, so these builtins read the text from
//! the arena and return new interned strings; `split` allocates one native
//! array via the existing heap API.

use super::Vm;
use super::heap::Heap;
use super::token::VmError;
use super::value::Value;

/// WTF-16 units of an argument: interned strings keep lone surrogates,
/// everything else goes through its formatted text.
pub(super) fn arg_units(heap: &Heap, value: &Value) -> Vec<u16> {
    match value {
        Value::Str(id) => heap.get_units(*id).to_vec(),
        other => other.format(heap).encode_utf16().collect(),
    }
}

/// First index of `needle` in `haystack` at or after unit `from`.
fn find_units(haystack: &[u16], needle: &[u16], from: usize) -> Option<usize> {
    let from = from.min(haystack.len());
    if needle.is_empty() {
        return Some(from);
    }
    haystack[from..]
        .windows(needle.len())
        .position(|window| window == needle)
        .map(|offset| offset + from)
}

/// Unit-wise case mapping: surrogate pairs map as scalars, lone halves
/// pass through verbatim.
fn map_case_units(units: &[u16], upper: bool) -> Vec<u16> {
    let mut out = Vec::with_capacity(units.len());
    let mut i = 0;
    while i < units.len() {
        let unit = units[i];
        let pair = (0xD800..0xDC00).contains(&unit)
            && matches!(units.get(i + 1), Some(&low) if (0xDC00..0xE000).contains(&low));
        let scalar = if pair {
            Some(0x10000 + ((u32::from(unit) - 0xD800) << 10) + (u32::from(units[i + 1]) - 0xDC00))
        } else {
            char::from_u32(u32::from(unit)).map(u32::from)
        };
        match scalar.and_then(char::from_u32) {
            Some(ch) => {
                let mapped: Vec<char> = if upper {
                    ch.to_uppercase().collect()
                } else {
                    ch.to_lowercase().collect()
                };
                for mapped_ch in mapped {
                    let mut buf = [0u16; 2];
                    out.extend_from_slice(mapped_ch.encode_utf16(&mut buf));
                }
            }
            None => out.push(unit),
        }
        i += if pair { 2 } else { 1 };
    }
    out
}

/// Trim bounds over units using the ECMA-262 White_Space +
/// line-terminator set (shared with the regexp `\\s` definition).
fn trim_bounds(units: &[u16], left: bool, right: bool) -> (usize, usize) {
    let set = super::exec_regexp::matching::space_ranges();
    let is_space = |unit: u16| {
        set.iter()
            .any(|&(lo, hi)| u32::from(unit) >= lo && u32::from(unit) <= hi)
    };
    let start = if left {
        units
            .iter()
            .position(|&u| !is_space(u))
            .unwrap_or(units.len())
    } else {
        0
    };
    let end = if right {
        units
            .iter()
            .rposition(|&u| !is_space(u))
            .map_or(start, |p| p + 1)
    } else {
        units.len()
    };
    (start, end.max(start))
}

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
            let needle = args.first().map_or_else(Vec::new, |v| arg_units(heap, v));
            let from = args.get(1).map_or(0, |v| v.to_i32(heap).max(0) as usize);
            match find_units(&units, &needle, from) {
                Some(index) => Value::Int(index as i32),
                None => Value::Int(-1),
            }
        }
        // String.prototype.lastIndexOf (ECMA-262 §22.1.3.12): search
        // backwards from the clamped position; empty needle matches there.
        1083 => {
            let needle = args.first().map_or_else(Vec::new, |v| arg_units(heap, v));
            let len = units.len();
            let pos = args.get(1).map_or(len, |v| v.to_i32(heap).max(0) as usize);
            let start = pos.min(len);
            if needle.is_empty() {
                return Value::Int(start as i32);
            }
            if needle.len() > len {
                return Value::Int(-1);
            }
            let from = start.min(len - needle.len());
            let found = (0..=from)
                .rev()
                .find(|&i| units[i..i + needle.len()] == needle[..]);
            match found {
                Some(index) => Value::Int(index as i32),
                None => Value::Int(-1),
            }
        }
        // String.prototype.toUpperCase / toLowerCase / trim
        23 => Value::Str(heap.intern_units(&map_case_units(&units, true))),
        24 => Value::Str(heap.intern_units(&map_case_units(&units, false))),
        25 => {
            let (lo, hi) = trim_bounds(&units, true, true);
            Value::Str(heap.intern_units(&units[lo..hi]))
        }
        // String.prototype.includes
        26 => {
            let needle = args.first().map_or_else(Vec::new, |v| arg_units(heap, v));
            let from = args.get(1).map_or(0, |v| v.to_i32(heap).max(0) as usize);
            Value::Bool(find_units(&units, &needle, from).is_some())
        }
        // String.prototype.split
        27 => {
            let separator = args.first().map_or_else(Vec::new, |v| arg_units(heap, v));
            let limit = args
                .get(1)
                .map_or(usize::MAX, |v| v.to_i32(heap).max(0) as usize);
            let parts: Vec<Value> = if separator.is_empty() {
                // ECMA-262 §22.1.3.20: empty separator splits into code
                // units (lone surrogate halves preserved via WTF-16).
                units
                    .iter()
                    .map(|&unit| Value::Str(heap.intern_units(&[unit])))
                    .take(limit)
                    .collect()
            } else {
                let mut parts = Vec::new();
                let mut start = 0usize;
                let mut from = 0usize;
                while parts.len() < limit {
                    match find_units(&units, &separator, from) {
                        Some(at) => {
                            parts.push(Value::Str(heap.intern_units(&units[start..at])));
                            from = at + separator.len();
                            start = from;
                        }
                        None => break,
                    }
                }
                if parts.len() < limit {
                    parts.push(Value::Str(heap.intern_units(&units[start..])));
                }
                parts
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
            let needle = args.first().map_or_else(Vec::new, |v| arg_units(heap, v));
            let pos = args
                .get(1)
                .map_or(0, |v| v.to_i32(heap).max(0) as usize)
                .min(units.len());
            Value::Bool(units[pos..].starts_with(&needle))
        }
        43 => {
            let needle = args.first().map_or_else(Vec::new, |v| arg_units(heap, v));
            let pos = args
                .get(1)
                .map_or(units.len(), |v| v.to_i32(heap).max(0) as usize)
                .min(units.len());
            Value::Bool(units[..pos].ends_with(&needle))
        }
        // String.prototype.padStart
        44 => {
            let target = args.first().map_or(0, |v| v.to_i32(heap)).max(0) as usize;
            let pad = args.get(1).map_or_else(|| vec![32], |v| arg_units(heap, v));
            if pad.is_empty() || units.len() >= target {
                return Value::Str(sid);
            }
            let missing = target - units.len();
            let mut out: Vec<u16> = pad.iter().copied().cycle().take(missing).collect();
            out.extend_from_slice(&units);
            Value::Str(heap.intern_units(&out))
        }
        // String.prototype.replace with a string pattern and literal replacement.
        45 => {
            let needle = args.first().map_or_else(Vec::new, |v| arg_units(heap, v));
            let replacement = args.get(1).map_or_else(Vec::new, |v| arg_units(heap, v));
            let at = if needle.is_empty() {
                0
            } else {
                match find_units(&units, &needle, 0) {
                    Some(at) => at,
                    None => return Value::Str(sid),
                }
            };
            // GetSubstitution for a string pattern (no capture groups):
            // $$, $&, $`, $' expand; other $x stay literal.
            let mut out: Vec<u16> = Vec::new();
            out.extend_from_slice(&units[..at]);
            let mut i = 0;
            while i < replacement.len() {
                if replacement[i] == 36 && i + 1 < replacement.len() {
                    match replacement[i + 1] {
                        36 => {
                            out.push(36);
                            i += 2;
                        }
                        38 => {
                            out.extend_from_slice(&units[at..at + needle.len()]);
                            i += 2;
                        }
                        96 => {
                            out.extend_from_slice(&units[..at]);
                            i += 2;
                        }
                        39 => {
                            out.extend_from_slice(&units[at + needle.len()..]);
                            i += 2;
                        }
                        _ => {
                            out.push(replacement[i]);
                            i += 1;
                        }
                    }
                } else {
                    out.push(replacement[i]);
                    i += 1;
                }
            }
            out.extend_from_slice(&units[at + needle.len()..]);
            Value::Str(heap.intern_units(&out))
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
        112 => {
            let (lo, hi) = trim_bounds(&units, true, false);
            Value::Str(heap.intern_units(&units[lo..hi]))
        }
        113 => {
            let (lo, hi) = trim_bounds(&units, false, true);
            Value::Str(heap.intern_units(&units[lo..hi]))
        }
        // String.prototype.repeat
        114 => {
            let raw = args.first().map_or(0.0, |v| v.to_f64(heap));
            let count = if raw.is_nan() { 0.0 } else { raw.trunc() };
            if count < 0.0 || (count.is_infinite() && !units.is_empty()) {
                return throw_range(vm, "Invalid count value");
            }
            if count.is_infinite() {
                return Value::Str(sid);
            }
            // Lengths are code units; cap the product so a hostile count
            // cannot allocate without bound (RangeError past the cap).
            if units.len() as f64 * count > 1_000_000.0 {
                return throw_range(vm, "Invalid string length");
            }
            let mut out = Vec::with_capacity(units.len() * count as usize);
            for _ in 0..count as usize {
                out.extend_from_slice(&units);
            }
            Value::Str(heap.intern_units(&out))
        }
        // String.prototype.padEnd
        115 => {
            let target = args.first().map_or(0, |v| v.to_i32(heap)).max(0) as usize;
            let pad = args.get(1).map_or_else(|| vec![32], |v| arg_units(heap, v));
            if pad.is_empty() || units.len() >= target {
                return Value::Str(sid);
            }
            let mut out = units.clone();
            out.extend(pad.iter().copied().cycle().take(target - units.len()));
            Value::Str(heap.intern_units(&out))
        }
        _ => Value::Undefined,
    }
}
