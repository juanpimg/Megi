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
        _ => Value::Undefined,
    }
}
