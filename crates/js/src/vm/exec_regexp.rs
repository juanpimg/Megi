//! Small regular-expression subset for the native VM (M-JS3).
//!
//! Supports literals, `.`, character classes (including ranges), `\\d`, `\\w`,
//! `\\s`, the `^`/`$` anchors and `*`, `+`, `?` quantifiers. This covers the
//! patterns used by common web scripts without pulling in a regex crate; the
//! DAG keeps `js` dependency-free apart from `megi-core`.

use super::heap::Heap;
use super::value::Value;

#[derive(Clone)]
enum Kind {
    Literal(char),
    Any,
    Class(Vec<char>),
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

fn parse(pattern: &str) -> Option<Vec<Atom>> {
    let chars: Vec<char> = pattern.chars().collect();
    let mut atoms = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        let (kind, consumed) = match chars[i] {
            '^' => (Kind::Start, 1),
            '$' => (Kind::End, 1),
            '.' => (Kind::Any, 1),
            '\\' => {
                let next = *chars.get(i + 1)?;
                match next {
                    'd' => (Kind::Digit, 2),
                    'w' => (Kind::Word, 2),
                    's' => (Kind::Space, 2),
                    other => (Kind::Literal(other), 2),
                }
            }
            '[' => {
                let end = chars[i + 1..].iter().position(|&c| c == ']')? + i + 1;
                let mut set = Vec::new();
                let mut j = i + 1;
                while j < end {
                    if j + 2 < end && chars[j + 1] == '-' {
                        let mut c = chars[j] as u32;
                        while c <= chars[j + 2] as u32 {
                            if let Some(ch) = char::from_u32(c) {
                                set.push(ch);
                            }
                            c += 1;
                        }
                        j += 3;
                    } else {
                        set.push(chars[j]);
                        j += 1;
                    }
                }
                (Kind::Class(set), end - i + 1)
            }
            other => (Kind::Literal(other), 1),
        };
        i += consumed;
        let quant = match chars.get(i) {
            Some('*') => Quant::Star,
            Some('+') => Quant::Plus,
            Some('?') => Quant::Quest,
            _ => Quant::One,
        };
        if !matches!(quant, Quant::One) {
            i += 1;
        }
        atoms.push(Atom { kind, quant });
    }
    Some(atoms)
}

fn accepts(kind: &Kind, ch: char) -> bool {
    match kind {
        Kind::Literal(c) => *c == ch,
        Kind::Any => true,
        Kind::Class(set) => set.contains(&ch),
        Kind::Digit => ch.is_ascii_digit(),
        Kind::Word => ch.is_ascii_alphanumeric() || ch == '_',
        Kind::Space => ch.is_whitespace(),
        Kind::Start | Kind::End => false,
    }
}

fn match_at(atoms: &[Atom], ai: usize, text: &[char], ti: usize) -> Option<usize> {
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

pub(super) fn find(pattern: &str, subject: &str) -> Option<(usize, usize)> {
    let atoms = parse(pattern)?;
    let text: Vec<char> = subject.chars().collect();
    let anchored = matches!(atoms.first(), Some(atom) if matches!(atom.kind, Kind::Start));
    let starts: Box<dyn Iterator<Item = usize>> = if anchored {
        Box::new(std::iter::once(0))
    } else {
        Box::new(0..=text.len())
    };
    for start in starts {
        if let Some(end) = match_at(&atoms, 0, &text, start) {
            return Some((start, end));
        }
    }
    None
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
            let obj = heap.alloc_object(None);
            let key = heap.intern("__pattern");
            let pattern_id = heap.intern(&pattern);
            heap.set_prop(obj, key, Value::Str(pattern_id));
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
            let subject = args.first().map_or_else(String::new, |v| v.format(heap));
            let Some((start, end)) = find(&pattern, &subject) else {
                return if id == 109 {
                    Value::Bool(false)
                } else {
                    Value::Null
                };
            };
            if id == 109 {
                return Value::Bool(true);
            }
            let matched: String = subject.chars().skip(start).take(end - start).collect();
            let matched_id = heap.intern(&matched);
            Value::Obj(heap.alloc_array(vec![Value::Str(matched_id)]))
        }
        _ => Value::Undefined,
    }
}
