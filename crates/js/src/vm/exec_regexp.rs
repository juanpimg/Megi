//! Small regular-expression subset for the native VM (M-JS3).
//!
//! Supports literals, `.`, character classes (including ranges), `\\d`, `\\w`,
//! `\\s`, the `^`/`$` anchors and `*`, `+`, `?` quantifiers. This covers the
//! patterns used by common web scripts without pulling in a regex crate; the
//! DAG keeps `js` dependency-free apart from `megi-core`.
//!
//! Matching follows ECMA-262 §22.2 unit semantics: without the `u` flag the
//! pattern and subject are UTF-16 code-unit sequences (`.` consumes one
//! unit, a quantifier binds to the preceding unit); with `u` they are
//! code-point sequences. Results are always reported as code-unit indices.

use super::heap::Heap;
use super::value::Value;

#[derive(Clone)]
enum Kind {
    Literal(u32),
    Any,
    Class(Vec<(u32, u32)>),
    Digit,
    Word,
    Space,
    Start,
    End,
}

#[derive(Clone, Copy)]
enum Quant {
    One,
    Star,
    Plus,
    Quest,
}

#[derive(Clone)]
struct Atom {
    kind: Kind,
    quant: Quant,
}

/// Match-domain scalars of a text: UTF-16 code units without `u`, code
/// points with `u`, both carried as `u32`.
fn domain_units(text: &str, unicode: bool) -> Vec<u32> {
    if unicode {
        text.chars().map(|c| c as u32).collect()
    } else {
        text.encode_utf16().map(u32::from).collect()
    }
}

fn parse(pattern: &str, unicode: bool) -> Option<Vec<Atom>> {
    let units = domain_units(pattern, unicode);
    let mut atoms = Vec::new();
    let mut i = 0;
    while i < units.len() {
        let (kind, consumed) = match char::from_u32(units[i]) {
            Some('^') => (Kind::Start, 1),
            Some('$') => (Kind::End, 1),
            Some('.') => (Kind::Any, 1),
            Some('\\') => {
                let next = *units.get(i + 1)?;
                match next {
                    x if x == u32::from('d') => (Kind::Digit, 2),
                    x if x == u32::from('w') => (Kind::Word, 2),
                    x if x == u32::from('s') => (Kind::Space, 2),
                    other => (Kind::Literal(other), 2),
                }
            }
            Some('[') => {
                let end = units[i + 1..].iter().position(|&c| c == u32::from(']'))? + i + 1;
                let mut ranges = Vec::new();
                let mut j = i + 1;
                while j < end {
                    if j + 2 < end && units[j + 1] == u32::from('-') {
                        ranges.push((units[j], units[j + 2]));
                        j += 3;
                    } else {
                        ranges.push((units[j], units[j]));
                        j += 1;
                    }
                }
                (Kind::Class(ranges), end - i + 1)
            }
            _ => (Kind::Literal(units[i]), 1),
        };
        i += consumed;
        let quant = match units.get(i).copied() {
            Some(x) if x == u32::from('*') => Quant::Star,
            Some(x) if x == u32::from('+') => Quant::Plus,
            Some(x) if x == u32::from('?') => Quant::Quest,
            _ => Quant::One,
        };
        if !matches!(quant, Quant::One) {
            i += 1;
        }
        atoms.push(Atom { kind, quant });
    }
    Some(atoms)
}

fn accepts(kind: &Kind, value: u32) -> bool {
    match kind {
        Kind::Literal(c) => *c == value,
        Kind::Any => true,
        Kind::Class(ranges) => ranges.iter().any(|&(lo, hi)| (lo..=hi).contains(&value)),
        Kind::Digit => matches!(value, 48..=57),
        Kind::Word => matches!(value, 48..=57 | 65..=90 | 97..=122 | 95),
        Kind::Space => char::from_u32(value).is_some_and(|c| c.is_whitespace()),
        Kind::Start | Kind::End => false,
    }
}

fn match_at(atoms: &[Atom], ai: usize, text: &[u32], ti: usize) -> Option<usize> {
    if ai == atoms.len() {
        return Some(ti);
    }
    let atom = &atoms[ai];
    match atom.kind {
        Kind::Start => {
            if ti == 0 {
                match_at(atoms, ai + 1, text, ti)
            } else {
                None
            }
        }
        Kind::End => {
            if ti == text.len() {
                match_at(atoms, ai + 1, text, ti)
            } else {
                None
            }
        }
        _ => {
            let mut count = 0usize;
            while ti + count < text.len() && accepts(&atom.kind, text[ti + count]) {
                count += 1;
            }
            let min = if matches!(atom.quant, Quant::One | Quant::Plus) {
                1
            } else {
                0
            };
            if count < min {
                return None;
            }
            let max = match atom.quant {
                Quant::One => 1usize.min(count),
                Quant::Quest => 1usize.min(count),
                _ => count,
            };
            for used in (min..=max).rev() {
                if let Some(end) = match_at(atoms, ai + 1, text, ti + used) {
                    return Some(end);
                }
            }
            None
        }
    }
}

/// Finds the first match of `pattern` in `subject` under `flags`, returning
/// code-unit indices `(start, end)` into the subject's UTF-16 encoding
/// (ECMA-262 §22.2: match ranges are code-unit based in both modes).
pub(super) fn find(pattern: &str, flags: &str, subject: &str) -> Option<(usize, usize)> {
    let unicode = flags.contains('u');
    let atoms = parse(pattern, unicode)?;
    let text = domain_units(subject, unicode);
    let anchored = matches!(atoms.first(), Some(atom) if matches!(atom.kind, Kind::Start));
    let starts: Box<dyn Iterator<Item = usize>> = if anchored {
        Box::new(std::iter::once(0))
    } else {
        Box::new(0..=text.len())
    };
    for start in starts {
        if let Some(end) = match_at(&atoms, 0, &text, start) {
            if unicode {
                let to_units = |idx: usize| -> usize {
                    text[..idx]
                        .iter()
                        .map(|&point| if point > 0xFFFF { 2 } else { 1 })
                        .sum()
                };
                return Some((to_units(start), to_units(end)));
            }
            return Some((start, end));
        }
    }
    None
}

/// Decodes subject code units `start..end` into a string. Lone surrogates
/// become U+FFFD: Rust strings cannot hold them, ECMA-262 strings can.
pub(super) fn unit_slice(subject: &str, start: usize, end: usize) -> String {
    let units: Vec<u16> = subject.encode_utf16().collect();
    String::from_utf16_lossy(units.get(start..end).unwrap_or(&[]))
}

fn property(this_val: Value, name: &str, heap: &Heap) -> Option<Value> {
    let Value::Obj(id) = this_val else {
        return None;
    };
    let obj = heap.object(id)?;
    for (&key, &slot) in &heap.shape(obj.shape).props {
        if heap.get_str(key) == name {
            return obj.slots.get(slot as usize).copied();
        }
    }
    None
}

/// Dispatches ids 108 (`RegExp`), 109 (`test`) and 110 (`exec`).
pub(super) fn regexp_builtin(id: u16, this_val: Value, args: &[Value], heap: &mut Heap) -> Value {
    match id {
        108 => {
            let pattern = args.first().map_or_else(String::new, |v| v.format(heap));
            let flags = args.get(1).map_or_else(String::new, |v| v.format(heap));
            let obj = heap.alloc_object(None);
            let key = heap.intern("__pattern");
            let pattern_id = heap.intern(&pattern);
            heap.set_prop(obj, key, Value::Str(pattern_id));
            let key = heap.intern("__flags");
            let flags_id = heap.intern(&flags);
            heap.set_prop(obj, key, Value::Str(flags_id));
            let key = heap.intern("test");
            heap.set_prop(obj, key, Value::NativeFunc(109));
            let key = heap.intern("exec");
            heap.set_prop(obj, key, Value::NativeFunc(110));
            Value::Obj(obj)
        }
        109 | 110 => {
            let Some(pattern) = property(this_val, "__pattern", heap).map(|v| v.format(heap))
            else {
                return Value::Undefined;
            };
            let flags =
                property(this_val, "__flags", heap).map_or_else(String::new, |v| v.format(heap));
            let subject = args.first().map_or_else(String::new, |v| v.format(heap));
            let Some((start, end)) = find(&pattern, &flags, &subject) else {
                return if id == 109 {
                    Value::Bool(false)
                } else {
                    Value::Null
                };
            };
            if id == 109 {
                return Value::Bool(true);
            }
            let matched = unit_slice(&subject, start, end);
            let matched_id = heap.intern(&matched);
            let array = heap.alloc_array(vec![Value::Str(matched_id)]);
            let index_key = heap.intern("index");
            heap.set_prop(array, index_key, Value::Int(start as i32));
            let input_key = heap.intern("input");
            let input_id = heap.intern(&subject);
            heap.set_prop(array, input_key, Value::Str(input_id));
            Value::Obj(array)
        }
        _ => Value::Undefined,
    }
}
