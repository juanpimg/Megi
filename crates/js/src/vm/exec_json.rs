//! `JSON.parse` and `JSON.stringify` for the native VM.
//!
//! A deliberately small, dependency-free implementation covering the values
//! that web fixtures actually carry: objects, dense arrays, strings, numbers,
//! booleans and null. Cyclic objects and values nested deeper than 64 levels
//! are rejected instead of recursing without a bound.

use std::collections::BTreeMap;

use super::heap::Heap;
use super::value::{ObjId, Value};

const MAX_DEPTH: usize = 64;

struct Parser<'a> {
    src: &'a [u8],
    pos: usize,
    depth: usize,
    heap: &'a mut Heap,
}

impl<'a> Parser<'a> {
    fn new(src: &'a str, heap: &'a mut Heap) -> Self {
        Self {
            src: src.as_bytes(),
            pos: 0,
            depth: 0,
            heap,
        }
    }

    fn skip_ws(&mut self) {
        while self.pos < self.src.len() && self.src[self.pos].is_ascii_whitespace() {
            self.pos += 1;
        }
    }

    fn take(&mut self, expected: u8) -> bool {
        self.skip_ws();
        if self.src.get(self.pos) == Some(&expected) {
            self.pos += 1;
            true
        } else {
            false
        }
    }

    fn parse_value(&mut self) -> Option<Value> {
        self.skip_ws();
        if self.depth >= MAX_DEPTH {
            return None;
        }
        match self.src.get(self.pos).copied()? {
            b'{' => self.parse_object(),
            b'[' => self.parse_array(),
            b'"' => self.parse_string().map(Value::Str),
            b't' if self.src[self.pos..].starts_with(b"true") => {
                self.pos += 4;
                Some(Value::Bool(true))
            }
            b'f' if self.src[self.pos..].starts_with(b"false") => {
                self.pos += 5;
                Some(Value::Bool(false))
            }
            b'n' if self.src[self.pos..].starts_with(b"null") => {
                self.pos += 4;
                Some(Value::Null)
            }
            b'-' | b'0'..=b'9' => self.parse_number(),
            _ => None,
        }
    }

    fn parse_object(&mut self) -> Option<Value> {
        self.pos += 1;
        self.depth += 1;
        let obj = self.heap.alloc_object(None);
        if self.take(b'}') {
            self.depth -= 1;
            return Some(Value::Obj(obj));
        }
        loop {
            self.skip_ws();
            let key = self.parse_string()?;
            if !self.take(b':') {
                return None;
            }
            let value = self.parse_value()?;
            self.heap.set_prop(obj, key, value);
            if self.take(b'}') {
                break;
            }
            if !self.take(b',') {
                return None;
            }
        }
        self.depth -= 1;
        Some(Value::Obj(obj))
    }

    fn parse_array(&mut self) -> Option<Value> {
        self.pos += 1;
        self.depth += 1;
        let mut elements = Vec::new();
        if self.take(b']') {
            self.depth -= 1;
            return Some(Value::Obj(self.heap.alloc_array(elements)));
        }
        loop {
            elements.push(self.parse_value()?);
            if self.take(b']') {
                break;
            }
            if !self.take(b',') {
                return None;
            }
        }
        self.depth -= 1;
        Some(Value::Obj(self.heap.alloc_array(elements)))
    }

    fn parse_string(&mut self) -> Option<super::value::StrId> {
        if self.src.get(self.pos) != Some(&b'"') {
            return None;
        }
        self.pos += 1;
        let mut out = String::new();
        while self.pos < self.src.len() {
            let ch = self.src[self.pos];
            self.pos += 1;
            match ch {
                b'"' => return Some(self.heap.intern(&out)),
                b'\\' => {
                    let esc = *self.src.get(self.pos)?;
                    self.pos += 1;
                    match esc {
                        b'"' => out.push('"'),
                        b'\\' => out.push('\\'),
                        b'/' => out.push('/'),
                        b'b' => out.push('\u{0008}'),
                        b'f' => out.push('\u{000C}'),
                        b'n' => out.push('\n'),
                        b'r' => out.push('\r'),
                        b't' => out.push('\t'),
                        b'u' => {
                            let digits = self.src.get(self.pos..self.pos + 4)?;
                            let text = std::str::from_utf8(digits).ok()?;
                            let code = u32::from_str_radix(text, 16).ok()?;
                            self.pos += 4;
                            out.push(char::from_u32(code)?);
                        }
                        _ => return None,
                    }
                }
                _ if ch < 0x20 => return None,
                _ => {
                    let start = self.pos - 1;
                    while self.pos < self.src.len() && self.src[self.pos] >= 0x80 {
                        self.pos += 1;
                    }
                    out.push_str(std::str::from_utf8(&self.src[start..self.pos]).ok()?);
                }
            }
        }
        None
    }

    fn parse_number(&mut self) -> Option<Value> {
        let start = self.pos;
        if self.src.get(self.pos) == Some(&b'-') {
            self.pos += 1;
        }
        while self.pos < self.src.len() && self.src[self.pos].is_ascii_digit() {
            self.pos += 1;
        }
        if self.src.get(self.pos) == Some(&b'.') {
            self.pos += 1;
            while self.pos < self.src.len() && self.src[self.pos].is_ascii_digit() {
                self.pos += 1;
            }
        }
        if matches!(self.src.get(self.pos), Some(b'e' | b'E')) {
            self.pos += 1;
            if matches!(self.src.get(self.pos), Some(b'+' | b'-')) {
                self.pos += 1;
            }
            let exp_start = self.pos;
            while self.pos < self.src.len() && self.src[self.pos].is_ascii_digit() {
                self.pos += 1;
            }
            if self.pos == exp_start {
                self.pos = start;
                return None;
            }
        }
        let text = std::str::from_utf8(&self.src[start..self.pos]).ok()?;
        text.parse::<f64>().ok().map(Value::from_f64)
    }
}

fn write_string(out: &mut String, text: &str) {
    out.push('"');
    for ch in text.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\u{0008}' => out.push_str("\\b"),
            '\u{000C}' => out.push_str("\\f"),
            c if c < '\u{0020}' => {
                use std::fmt::Write as _;
                let _ = write!(out, "\\u{:04x}", c as u32);
            }
            c => out.push(c),
        }
    }
    out.push('"');
}

fn write_value(
    value: Value,
    heap: &Heap,
    out: &mut String,
    depth: usize,
    seen: &mut Vec<ObjId>,
) -> bool {
    match value {
        Value::Undefined => {
            out.push_str("null");
            true
        }
        Value::Null => {
            out.push_str("null");
            true
        }
        Value::Bool(b) => {
            out.push_str(if b { "true" } else { "false" });
            true
        }
        Value::Int(n) => {
            use std::fmt::Write as _;
            let _ = write!(out, "{n}");
            true
        }
        Value::Num(n) => {
            use std::fmt::Write as _;
            if n.is_finite() {
                let _ = write!(out, "{n}");
            } else {
                out.push_str("null");
            }
            true
        }
        Value::Str(id) => {
            write_string(out, &heap.get_str(id));
            true
        }
        Value::Obj(id) => {
            if depth >= MAX_DEPTH || seen.contains(&id) {
                return false;
            }
            seen.push(id);
            let Some(obj) = heap.object(id) else {
                seen.pop();
                return false;
            };
            let ok = if let Some(elements) = &obj.array_elements {
                out.push('[');
                let mut first = true;
                for element in elements {
                    if !first {
                        out.push(',');
                    }
                    first = false;
                    if !write_value(*element, heap, out, depth + 1, seen) {
                        out.push_str("null");
                    }
                }
                out.push(']');
                true
            } else {
                let mut props: BTreeMap<String, Value> = BTreeMap::new();
                for (key, &slot) in &heap.shape(obj.shape).props {
                    if let Some(&value) = obj.slots.get(slot as usize) {
                        props.insert(heap.get_str(*key), value);
                    }
                }
                out.push('{');
                let mut first = true;
                for (key, value) in props {
                    if matches!(
                        value,
                        Value::Func(_) | Value::NativeFunc(_) | Value::Undefined
                    ) {
                        continue;
                    }
                    if !first {
                        out.push(',');
                    }
                    first = false;
                    write_string(out, &key);
                    out.push(':');
                    if !write_value(value, heap, out, depth + 1, seen) {
                        return false;
                    }
                }
                out.push('}');
                true
            };
            seen.pop();
            ok
        }
        Value::Func(_) | Value::NativeFunc(_) | Value::Accessor(_) => {
            out.push_str("null");
            true
        }
    }
}

/// Dispatches ids 37 (`JSON.parse`) and 38 (`JSON.stringify`).
pub(crate) fn json_builtin(id: u16, args: &[Value], heap: &mut Heap) -> Value {
    match id {
        37 => {
            let Some(text) = args.first().map(|v| v.format(heap)) else {
                return Value::Undefined;
            };
            Parser::new(&text, heap)
                .parse_value()
                .unwrap_or(Value::Undefined)
        }
        38 => {
            let Some(value) = args.first().copied() else {
                return Value::Undefined;
            };
            let mut out = String::new();
            if !write_value(value, heap, &mut out, 0, &mut Vec::new()) {
                return Value::Undefined;
            }
            Value::Str(heap.intern(&out))
        }
        _ => Value::Undefined,
    }
}
