//! `String.prototype` subset for the native VM (M-JS3).
//!
//! String values are interned `StrId`s, so these builtins read the text from
//! the arena and return new interned strings; `split` allocates one native
//! array via the existing heap API.

use super::heap::Heap;
use super::value::Value;

pub(super) fn string_builtin(id: u16, this_val: Value, args: &[Value], heap: &mut Heap) -> Value {
    let Value::Str(sid) = this_val else {
        return Value::Undefined;
    };
    let text = heap.get_str(sid).to_owned();
    match id {
        // String.prototype.charAt
        20 => {
            let index = args.first().map_or(0, |v| v.to_i32(heap)).max(0) as usize;
            let mut buffer = [0_u8; 4];
            match text.chars().nth(index) {
                Some(ch) => Value::Str(heap.intern(ch.encode_utf8(&mut buffer))),
                None => Value::Str(heap.intern("")),
            }
        }
        // String.prototype.slice: negative indices count from the end.
        21 => {
            let chars: Vec<char> = text.chars().collect();
            let resolve = |value: i32| -> usize {
                if value < 0 {
                    (chars.len() as i64 + i64::from(value)).max(0) as usize
                } else {
                    (value as usize).min(chars.len())
                }
            };
            let start = resolve(args.first().map_or(0, |v| v.to_i32(heap)));
            let end = match args.get(1) {
                Some(v) => resolve(v.to_i32(heap)),
                None => chars.len(),
            };
            Value::Str(heap.intern(&chars[start..end.max(start)].iter().collect::<String>()))
        }
        // String.prototype.indexOf
        22 => {
            let needle = args.first().map_or_else(String::new, |v| v.format(heap));
            let from = args.get(1).map_or(0, |v| v.to_i32(heap).max(0) as usize);
            if needle.is_empty() {
                return Value::Int(from.min(text.chars().count()) as i32);
            }
            match text.get(from..).and_then(|tail| tail.find(needle.as_str())) {
                Some(offset) => Value::Int(text[..from + offset].chars().count() as i32),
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
                let mut buffer = [0_u8; 4];
                text.chars()
                    .map(|ch| Value::Str(heap.intern(ch.encode_utf8(&mut buffer))))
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
            match text.chars().nth(index) {
                Some(ch) => Value::Int(ch as i32),
                None => Value::from_f64(f64::NAN),
            }
        }
        // String.prototype.substring: unlike slice, negative indices clamp to zero
        // and the endpoints are swapped when start > end.
        41 => {
            let len = text.chars().count() as i32;
            let clamp = |v: i32| v.clamp(0, len);
            let start = clamp(args.first().map_or(0, |v| v.to_i32(heap)));
            let end = match args.get(1) {
                Some(v) => clamp(v.to_i32(heap)),
                None => len,
            };
            let chars: Vec<char> = text.chars().collect();
            Value::Str(
                heap.intern(
                    &chars[start as usize..end.max(start) as usize]
                        .iter()
                        .collect::<String>(),
                ),
            )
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
            if pad.is_empty() || text.chars().count() >= target {
                return Value::Str(sid);
            }
            let mut out = String::new();
            let missing = target - text.chars().count();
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
        // carrying `index`/`input`. Capture groups are not yet exposed by
        // the regex subset engine, so the array holds only the full match.
        607 => {
            let pattern = match args.first().copied() {
                Some(Value::Obj(obj)) => heap
                    .find_prop_name(obj, "__pattern")
                    .map_or_else(String::new, |v| v.format(heap)),
                Some(other) => other.format(heap),
                None => String::new(),
            };
            match super::exec_regexp::find(&pattern, &text) {
                None => Value::Null,
                Some((start, end)) => {
                    let matched: String = text.chars().skip(start).take(end - start).collect();
                    let matched_id = heap.intern(&matched);
                    let array = heap.alloc_array(vec![Value::Str(matched_id)]);
                    let index_key = heap.intern("index");
                    heap.set_prop(array, index_key, Value::Int(start as i32));
                    let input_key = heap.intern("input");
                    let input = heap.intern(&text);
                    heap.set_prop(array, input_key, Value::Str(input));
                    Value::Obj(array)
                }
            }
        }
        // String.prototype.trimStart / trimEnd
        112 => Value::Str(heap.intern(text.trim_start())),
        113 => Value::Str(heap.intern(text.trim_end())),
        // String.prototype.repeat
        114 => {
            let count = args.first().map_or(0, |v| v.to_i32(heap)).max(0) as usize;
            Value::Str(heap.intern(&text.repeat(count)))
        }
        // String.prototype.padEnd
        115 => {
            let target = args.first().map_or(0, |v| v.to_i32(heap)).max(0) as usize;
            let pad = args
                .get(1)
                .map_or_else(|| " ".to_owned(), |v| v.format(heap));
            let len = text.chars().count();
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
