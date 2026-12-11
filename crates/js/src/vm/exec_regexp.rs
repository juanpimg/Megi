//! Small regular-expression subset for the native VM (M-JS3).
//!
//! Supports literals, `.`, character classes (including ranges and
//! negation), `\\d`, `\\w`, `\\s`, `\\b`, the `^`/`$` anchors, capturing
//! and non-capturing groups, alternation, backreferences, and the
//! `*`, `+`, `?`, `{n}`, `{n,}`, `{n,m}` quantifiers (greedy or lazy),
//! plus the `i`, `m` and `u` flags. This covers the patterns used by
//! common web scripts without pulling in a regex crate; the DAG keeps
//! `js` dependency-free apart from `megi-core`.
//!
//! Matching follows ECMA-262 §22.2 unit semantics: without the `u` flag the
//! pattern and subject are UTF-16 code-unit sequences (`.` consumes one
//! unit, a quantifier binds to the preceding unit); with `u` they are
//! code-point sequences. `find` always reports code-unit indices.
//! Lookahead/lookbehind assertions are supported; captures from
//! quantified groups inside a lookbehind may differ from ECMA-262's
//! reversed evaluation (subset simplification, see `exec_regexp_match`).

use super::heap::Heap;
use super::value::Value;

#[path = "exec_regexp_match.rs"]
mod matching;

use matching::{Caps, Flags, Kind, Node, Quant, Term, fold};

/// Match-domain scalars of a text: UTF-16 code units without `u`, code
/// points with `u`, both carried as `u32`.
fn domain_units(text: &str, unicode: bool) -> Vec<u32> {
    if unicode {
        text.chars().map(|c| c as u32).collect()
    } else {
        text.encode_utf16().map(u32::from).collect()
    }
}

struct Parser {
    units: Vec<u32>,
    pos: usize,
    groups: usize,
    /// Capture names by capture index (slot 0 unused); raw domain units
    /// converted to strings in `find`, which knows the unicode mode.
    names: Vec<Option<Vec<u32>>>,
    ignore_case: bool,
    /// Largest domain scalar (0xFFFF units / 0x10FFFF points); bound for
    /// complement escapes (`\D`, `\W`, `\S`) inside classes.
    max_unit: u32,
}

impl Parser {
    fn peek(&self) -> Option<u32> {
        self.units.get(self.pos).copied()
    }

    fn bump(&mut self) -> Option<u32> {
        let unit = self.peek()?;
        self.pos += 1;
        Some(unit)
    }

    fn parse_alt(&mut self, in_group: bool) -> Option<Vec<Vec<Term>>> {
        let mut branches = vec![self.parse_seq(in_group)?];
        while self.peek() == Some(u32::from('|')) {
            self.bump();
            branches.push(self.parse_seq(in_group)?);
        }
        Some(branches)
    }

    fn parse_seq(&mut self, in_group: bool) -> Option<Vec<Term>> {
        let mut terms = Vec::new();
        loop {
            match self.peek() {
                None => break,
                Some(c) if c == u32::from('|') => break,
                Some(c) if c == u32::from(')') => {
                    if in_group {
                        break;
                    }
                    return None;
                }
                _ => terms.push(self.parse_term()?),
            }
        }
        Some(terms)
    }

    fn parse_term(&mut self) -> Option<Term> {
        let node = self.parse_atom()?;
        let quant = self.parse_quantifier();
        Some(Term { node, quant })
    }

    fn parse_atom(&mut self) -> Option<Node> {
        let unit = self.bump()?;
        match char::from_u32(unit) {
            Some('^') => Some(Node::AnchorStart),
            Some('$') => Some(Node::AnchorEnd),
            Some('.') => Some(Node::Atom(Kind::Any)),
            Some('(') => self.parse_group(),
            Some('[') => self.parse_class(),
            Some('\\') => self.parse_escape(),
            _ => Some(Node::Atom(Kind::Literal(unit))),
        }
    }

    fn parse_group(&mut self) -> Option<Node> {
        // Lookahead / lookbehind assertions: zero-width, no own capture
        // (captures inside persist when the assertion is positive).
        if self.peek() == Some(u32::from('?')) {
            let inquiry = self.units.get(self.pos + 1).copied();
            let behind = inquiry == Some(u32::from('<'));
            let sign = if behind {
                self.units.get(self.pos + 2).copied()
            } else {
                inquiry
            };
            if let Some(c) = sign.filter(|c| *c == u32::from('=') || *c == u32::from('!')) {
                self.pos += if behind { 3 } else { 2 };
                let branches = self.parse_alt(true)?;
                if self.bump() != Some(u32::from(')')) {
                    return None;
                }
                return Some(Node::Lookahead {
                    branches,
                    negated: c == u32::from('!'),
                    behind,
                });
            }
        }
        let mut capture = None;
        if self.peek() == Some(u32::from('?')) {
            self.bump();
            match self.peek() {
                Some(c) if c == u32::from(':') => {
                    self.bump();
                }
                Some(c) if c == u32::from('<') => {
                    self.bump();
                    match self.peek() {
                        Some(c) if c == u32::from('=') || c == u32::from('!') => return None,
                        _ => {
                            let mut name_units = Vec::new();
                            while let Some(c) = self.peek() {
                                if c == u32::from('>') {
                                    break;
                                }
                                if c == u32::from(')') || c == u32::from('|') {
                                    return None;
                                }
                                name_units.push(c);
                                self.bump();
                            }
                            if self.bump() != Some(u32::from('>')) || name_units.is_empty() {
                                return None;
                            }
                            self.groups += 1;
                            capture = Some(self.groups);
                            self.names.push(Some(name_units));
                        }
                    }
                }
                _ => return None,
            }
        } else {
            self.groups += 1;
            capture = Some(self.groups);
            self.names.push(None);
        }
        let branches = self.parse_alt(true)?;
        if self.bump() != Some(u32::from(')')) {
            return None;
        }
        Some(Node::Group { capture, branches })
    }

    fn parse_class(&mut self) -> Option<Node> {
        let negated = if self.peek() == Some(u32::from('^')) {
            self.bump();
            true
        } else {
            false
        };
        let mut ranges = Vec::new();
        let mut first = true;
        loop {
            let unit = *self.units.get(self.pos)?;
            if unit == u32::from(']') && !first {
                self.pos += 1;
                break;
            }
            first = false;
            match matching::class_atom(&self.units, &mut self.pos, self.max_unit)? {
                matching::ClassAtom::Ranges(set) => ranges.extend(set),
                matching::ClassAtom::Single(lo) => {
                    let range_ahead = self.peek() == Some(u32::from('-'))
                        && self
                            .units
                            .get(self.pos + 1)
                            .is_some_and(|&n| n != u32::from(']'));
                    if range_ahead {
                        self.bump();
                        match matching::class_atom(&self.units, &mut self.pos, self.max_unit)? {
                            matching::ClassAtom::Single(hi) => {
                                ranges.push((lo, hi));
                                if self.ignore_case {
                                    ranges.push((fold(lo), fold(hi)));
                                }
                            }
                            matching::ClassAtom::Ranges(set) => {
                                // Annex B style: `a-\d` reads as `a`, `-`, digit set.
                                ranges.push((lo, lo));
                                ranges.push((u32::from('-'), u32::from('-')));
                                ranges.extend(set);
                            }
                        }
                    } else {
                        ranges.push((lo, lo));
                        if self.ignore_case {
                            let folded = fold(lo);
                            if folded != lo {
                                ranges.push((folded, folded));
                            }
                        }
                    }
                }
            }
        }
        Some(Node::Atom(Kind::Class(ranges, negated)))
    }

    fn parse_escape(&mut self) -> Option<Node> {
        let escaped = self.bump()?;
        Some(match escaped {
            x if x == u32::from('d') => Node::Atom(Kind::Digit),
            x if x == u32::from('w') => Node::Atom(Kind::Word),
            x if x == u32::from('s') => Node::Atom(Kind::Space),
            x if x == u32::from('b') => Node::WordBoundary(true),
            x if x == u32::from('B') => Node::WordBoundary(false),
            x if x == u32::from('n') => Node::Atom(Kind::Literal(10)),
            x if x == u32::from('r') => Node::Atom(Kind::Literal(13)),
            x if x == u32::from('t') => Node::Atom(Kind::Literal(9)),
            x if x == u32::from('0') => Node::Atom(Kind::Literal(0)),
            x if (49..=57).contains(&x) => Node::Backref((x - 48) as usize),
            other => Node::Atom(Kind::Literal(other)),
        })
    }

    fn parse_quantifier(&mut self) -> Quant {
        let (min, max) = match self.peek() {
            Some(c) if c == u32::from('*') => {
                self.bump();
                (0, None)
            }
            Some(c) if c == u32::from('+') => {
                self.bump();
                (1, None)
            }
            Some(c) if c == u32::from('?') => {
                self.bump();
                (0, Some(1))
            }
            Some(c) if c == u32::from('{') => match self.parse_bounds() {
                Some(bounds) => bounds,
                None => return Quant::ONE,
            },
            _ => return Quant::ONE,
        };
        let greedy = if self.peek() == Some(u32::from('?')) {
            self.bump();
            false
        } else {
            true
        };
        Quant { min, max, greedy }
    }

    fn parse_bounds(&mut self) -> Option<(u32, Option<u32>)> {
        let save = self.pos;
        self.bump(); // '{'
        let take_digits = |parser: &mut Self| -> Option<u32> {
            let mut value: u32 = 0;
            let mut any = false;
            while let Some(c) = parser.peek() {
                if !(48..=57).contains(&c) {
                    break;
                }
                value = value
                    .saturating_mul(10)
                    .saturating_add(c - 48)
                    .min(1_000_000);
                any = true;
                parser.bump();
            }
            any.then_some(value)
        };
        let fail = |parser: &mut Self| {
            parser.pos = save;
            None
        };
        let min = take_digits(self);
        match self.peek() {
            Some(c) if c == u32::from('}') => {
                let min = min?;
                self.bump();
                Some((min, Some(min)))
            }
            Some(c) if c == u32::from(',') => {
                let min = min.unwrap_or(0);
                self.bump();
                let max = take_digits(self);
                if self.peek() == Some(u32::from('}')) && max.is_none_or(|m| m >= min) {
                    self.bump();
                    Some((min, max))
                } else {
                    fail(self)
                }
            }
            _ => fail(self),
        }
    }
}

/// One match: code-unit range plus capture groups (1-based slots, index 0
/// unused), all as code-unit indices into the subject.
pub(super) struct RegexMatch {
    pub start: usize,
    pub end: usize,
    pub groups: Vec<Option<(usize, usize)>>,
    /// Capture names by capture index (slot 0 unused).
    pub names: Vec<Option<String>>,
}

/// Finds the first match of `pattern` in `subject` under `flags`
/// (ECMA-262 §22.2: match ranges are code-unit based in both modes).
pub(super) fn find(pattern: &str, flags_text: &str, subject: &str) -> Option<RegexMatch> {
    let flags = Flags::parse(flags_text);
    let units = domain_units(pattern, flags.unicode);
    let mut parser = Parser {
        units,
        pos: 0,
        groups: 0,
        names: vec![None],
        ignore_case: flags.ignore_case,
        max_unit: if flags.unicode { 0x10_FFFF } else { 0xFFFF },
    };
    let branches = parser.parse_alt(false)?;
    if parser.pos != parser.units.len() {
        return None;
    }
    let text = domain_units(subject, flags.unicode);
    let to_units = |idx: usize, text: &[u32]| -> usize {
        if flags.unicode {
            text[..idx]
                .iter()
                .map(|&point| if point > 0xFFFF { 2 } else { 1 })
                .sum()
        } else {
            idx
        }
    };
    let mut budget = matching::STEP_BUDGET;
    for start in 0..=text.len() {
        let mut caps: Caps = vec![None; parser.groups + 1];
        if let Some(end) =
            matching::match_alt(&branches, &text, start, &mut caps, flags, &mut budget)
        {
            let groups = caps
                .iter()
                .map(|group| group.map(|(s, e)| (to_units(s, &text), to_units(e, &text))))
                .collect();
            let names = matching::group_names(&parser.names, flags.unicode);
            return Some(RegexMatch {
                start: to_units(start, &text),
                end: to_units(end, &text),
                groups,
                names,
            });
        }
        if budget == 0 {
            return None;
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

/// Builds the match result array `[full, group1, ...]` with `index`/`input`
/// properties (ECMA-262 §22.2.7.1 RegExpBuiltinExec / §22.1.3.13).
pub(super) fn match_array(heap: &mut Heap, subject: &str, matched: &RegexMatch) -> Value {
    let mut elements = vec![Value::Str(heap.intern(&unit_slice(
        subject,
        matched.start,
        matched.end,
    )))];
    for group in matched.groups.iter().skip(1) {
        elements.push(match group {
            Some((start, end)) => Value::Str(heap.intern(&unit_slice(subject, *start, *end))),
            None => Value::Undefined,
        });
    }
    let array = heap.alloc_array(elements);
    let index_key = heap.intern("index");
    heap.set_prop(array, index_key, Value::Int(matched.start as i32));
    let input_key = heap.intern("input");
    let input_id = heap.intern(subject);
    heap.set_prop(array, input_key, Value::Str(input_id));
    // ECMA-262 §22.2.7.1: `groups` is a null-prototype object of named
    // captures, or undefined when the pattern names no groups.
    let groups_value = if matched.names.iter().skip(1).any(Option::is_some) {
        let groups_obj = heap.alloc_object(None);
        for (index, name) in matched.names.iter().enumerate().skip(1) {
            if let Some(name) = name {
                let value = match matched.groups[index] {
                    Some((start, end)) => Value::Str(heap.intern(&unit_slice(subject, start, end))),
                    None => Value::Undefined,
                };
                let key = heap.intern(name);
                heap.set_prop(groups_obj, key, value);
            }
        }
        Value::Obj(groups_obj)
    } else {
        Value::Undefined
    };
    let groups_key = heap.intern("groups");
    heap.set_prop(array, groups_key, groups_value);
    Value::Obj(array)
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
            let Some(matched) = find(&pattern, &flags, &subject) else {
                return if id == 109 {
                    Value::Bool(false)
                } else {
                    Value::Null
                };
            };
            if id == 109 {
                return Value::Bool(true);
            }
            match_array(heap, &subject, &matched)
        }
        _ => Value::Undefined,
    }
}
