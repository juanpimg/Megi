//! Backtracking matcher for the regexp subset (split from `exec_regexp`
//! for the per-file size cap): pattern AST, `i` flag folding, and the
//! recursive matcher with capture state.

#[derive(Clone)]
pub(super) enum Kind {
    Literal(u32),
    Any,
    Class(Vec<(u32, u32)>, bool),
    Digit,
    Word,
    Space,
}

#[derive(Clone, Copy)]
pub(super) struct Quant {
    pub(super) min: u32,
    pub(super) max: Option<u32>,
    pub(super) greedy: bool,
}

impl Quant {
    pub(super) const ONE: Self = Self {
        min: 1,
        max: Some(1),
        greedy: true,
    };
}

#[derive(Clone)]
pub(super) enum Node {
    Atom(Kind),
    AnchorStart,
    AnchorEnd,
    WordBoundary(bool),
    Backref(usize),
    Lookahead {
        branches: Vec<Vec<Term>>,
        negated: bool,
        behind: bool,
    },
    Group {
        capture: Option<usize>,
        branches: Vec<Vec<Term>>,
    },
}

#[derive(Clone)]
pub(super) struct Term {
    pub(super) node: Node,
    pub(super) quant: Quant,
}

#[derive(Clone, Copy, Default)]
pub(super) struct Flags {
    pub(super) unicode: bool,
    pub(super) ignore_case: bool,
    pub(super) multiline: bool,
}

impl Flags {
    pub(super) fn parse(text: &str) -> Self {
        Self {
            unicode: text.contains('u'),
            ignore_case: text.contains('i'),
            multiline: text.contains('m'),
        }
    }
}

/// Simple (1:1) case fold for `i` matching; identity outside scalar range.
pub(super) fn fold(value: u32) -> u32 {
    char::from_u32(value)
        .and_then(|c| c.to_lowercase().next())
        .map_or(value, |c| c as u32)
}

fn is_line_terminator(value: u32) -> bool {
    matches!(value, 10 | 13 | 0x2028 | 0x2029)
}

fn is_word(value: u32) -> bool {
    matches!(value, 48..=57 | 65..=90 | 97..=122 | 95)
}

fn accepts(kind: &Kind, value: u32, ignore_case: bool) -> bool {
    match kind {
        Kind::Literal(c) => {
            if ignore_case {
                fold(*c) == fold(value)
            } else {
                *c == value
            }
        }
        Kind::Any => true,
        Kind::Class(ranges, negated) => {
            let inside = ranges.iter().any(|&(lo, hi)| (lo..=hi).contains(&value));
            inside != *negated
        }
        Kind::Digit => matches!(value, 48..=57),
        Kind::Word => is_word(value),
        Kind::Space => char::from_u32(value).is_some_and(|c| c.is_whitespace()),
    }
}

/// Capture slots (1-based; index 0 unused), as domain-index ranges.
pub(super) type Caps = Vec<Option<(usize, usize)>>;

/// Per-`find` step budget so pathological group repetitions fail the match
/// instead of overflowing the stack.
pub(super) const STEP_BUDGET: u32 = 200_000;

fn spend(budget: &mut u32) -> bool {
    if *budget == 0 {
        return false;
    }
    *budget -= 1;
    true
}

pub(super) fn match_alt(
    branches: &[Vec<Term>],
    text: &[u32],
    pos: usize,
    caps: &mut Caps,
    flags: Flags,
    budget: &mut u32,
) -> Option<usize> {
    for branch in branches {
        let snapshot = caps.clone();
        if let Some(end) = match_terms(branch, 0, text, pos, caps, flags, budget) {
            return Some(end);
        }
        *caps = snapshot;
    }
    None
}

fn match_terms(
    terms: &[Term],
    idx: usize,
    text: &[u32],
    pos: usize,
    caps: &mut Caps,
    flags: Flags,
    budget: &mut u32,
) -> Option<usize> {
    if !spend(budget) {
        return None;
    }
    if idx == terms.len() {
        return Some(pos);
    }
    let term = &terms[idx];
    match &term.node {
        Node::Atom(kind) => {
            let mut count = 0u32;
            while (pos as u32 + count) < text.len() as u32
                && accepts(kind, text[pos + count as usize], flags.ignore_case)
            {
                count += 1;
            }
            if count < term.quant.min {
                return None;
            }
            let maxrep = term.quant.max.map_or(count, |m| m.min(count));
            if term.quant.greedy {
                for used in (term.quant.min..=maxrep).rev() {
                    if let Some(end) = match_terms(
                        terms,
                        idx + 1,
                        text,
                        pos + used as usize,
                        caps,
                        flags,
                        budget,
                    ) {
                        return Some(end);
                    }
                }
            } else {
                for used in term.quant.min..=maxrep {
                    if let Some(end) = match_terms(
                        terms,
                        idx + 1,
                        text,
                        pos + used as usize,
                        caps,
                        flags,
                        budget,
                    ) {
                        return Some(end);
                    }
                }
            }
            None
        }
        Node::AnchorStart => {
            let ok = pos == 0 || (flags.multiline && pos > 0 && is_line_terminator(text[pos - 1]));
            if ok {
                match_terms(terms, idx + 1, text, pos, caps, flags, budget)
            } else {
                None
            }
        }
        Node::AnchorEnd => {
            let ok = pos == text.len()
                || (flags.multiline && pos < text.len() && is_line_terminator(text[pos]));
            if ok {
                match_terms(terms, idx + 1, text, pos, caps, flags, budget)
            } else {
                None
            }
        }
        Node::WordBoundary(want) => {
            let before = pos > 0 && is_word(text[pos - 1]);
            let after = pos < text.len() && is_word(text[pos]);
            if (before != after) == *want {
                match_terms(terms, idx + 1, text, pos, caps, flags, budget)
            } else {
                None
            }
        }
        // Quantifiers on assertions are parsed but ignored (zero-width).
        Node::Lookahead {
            branches,
            negated,
            behind,
        } => {
            if eval_lookaround(branches, *negated, *behind, text, pos, caps, flags, budget) {
                match_terms(terms, idx + 1, text, pos, caps, flags, budget)
            } else {
                None
            }
        }
        Node::Backref(_) | Node::Group { .. } => {
            match_repeat(terms, idx, text, pos, caps, 0, flags, budget)
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn match_repeat(
    terms: &[Term],
    idx: usize,
    text: &[u32],
    pos: usize,
    caps: &mut Caps,
    count: u32,
    flags: Flags,
    budget: &mut u32,
) -> Option<usize> {
    if !spend(budget) {
        return None;
    }
    let term = &terms[idx];
    let can_more = term.quant.max.is_none_or(|max| count < max);
    let satisfied = count >= term.quant.min;
    if term.quant.greedy {
        if can_more && let Some(end) = match_more(terms, idx, text, pos, caps, count, flags, budget)
        {
            return Some(end);
        }
        if satisfied {
            return match_terms(terms, idx + 1, text, pos, caps, flags, budget);
        }
        None
    } else {
        if satisfied && let Some(end) = match_terms(terms, idx + 1, text, pos, caps, flags, budget)
        {
            return Some(end);
        }
        if can_more {
            return match_more(terms, idx, text, pos, caps, count, flags, budget);
        }
        None
    }
}

/// One more iteration of a quantified group/backref term, then the rest of
/// the repetition. Restores captures on any failure path.
#[allow(clippy::too_many_arguments)]
fn match_more(
    terms: &[Term],
    idx: usize,
    text: &[u32],
    pos: usize,
    caps: &mut Caps,
    count: u32,
    flags: Flags,
    budget: &mut u32,
) -> Option<usize> {
    let snapshot = caps.clone();
    let result = match match_node_once(&terms[idx].node, text, pos, caps, flags, budget) {
        Some(end) if end != pos => {
            match_repeat(terms, idx, text, end, caps, count + 1, flags, budget)
        }
        Some(_) => {
            // Zero-width iteration: repeating further cannot progress.
            if count + 1 >= terms[idx].quant.min {
                match_terms(terms, idx + 1, text, pos, caps, flags, budget)
            } else {
                None
            }
        }
        None => None,
    };
    if result.is_none() {
        *caps = snapshot;
    }
    result
}

/// Evaluates a lookahead (`behind == false`, anchored at `pos`) or a
/// lookbehind (some start whose match ends exactly at `pos`, tried from
/// `pos` downwards). Positive assertions keep their captures; negative
/// ones restore them. Captures from quantified groups inside a lookbehind
/// may differ from ECMA-262's reversed evaluation (subset simplification).
#[allow(clippy::too_many_arguments)]
fn eval_lookaround(
    branches: &[Vec<Term>],
    negated: bool,
    behind: bool,
    text: &[u32],
    pos: usize,
    caps: &mut Caps,
    flags: Flags,
    budget: &mut u32,
) -> bool {
    if !behind {
        let snapshot = caps.clone();
        let matched = match_alt(branches, text, pos, caps, flags, budget).is_some();
        if negated {
            *caps = snapshot;
            !matched
        } else {
            matched
        }
    } else {
        for start in (0..=pos).rev() {
            if !spend(budget) {
                return false;
            }
            let snapshot = caps.clone();
            if match_alt(branches, text, start, caps, flags, budget) == Some(pos) {
                if negated {
                    *caps = snapshot;
                    return false;
                }
                return true;
            }
            *caps = snapshot;
        }
        negated
    }
}

fn match_node_once(
    node: &Node,
    text: &[u32],
    pos: usize,
    caps: &mut Caps,
    flags: Flags,
    budget: &mut u32,
) -> Option<usize> {
    match node {
        Node::Backref(n) => {
            let captured = caps.get(*n).copied().flatten();
            let Some((start, end)) = captured else {
                return Some(pos);
            };
            let len = end - start;
            let target = text.get(pos..pos + len)?;
            let source = &text[start..end];
            let equal = if flags.ignore_case {
                target.iter().zip(source).all(|(&a, &b)| fold(a) == fold(b))
            } else {
                target == source
            };
            equal.then_some(pos + len)
        }
        Node::Group { capture, branches } => {
            for branch in branches {
                let snapshot = caps.clone();
                if let Some(end) = match_terms(branch, 0, text, pos, caps, flags, budget) {
                    if let Some(index) = capture
                        && let Some(slot) = caps.get_mut(*index)
                    {
                        *slot = Some((pos, end));
                    }
                    return Some(end);
                }
                *caps = snapshot;
            }
            None
        }
        _ => None,
    }
}

/// ECMA-262 §22.2.2.2.2 `\s` set (White_Space + line terminators), sorted.
fn space_ranges() -> Vec<(u32, u32)> {
    vec![
        (9, 13),
        (32, 32),
        (0xA0, 0xA0),
        (0x1680, 0x1680),
        (0x2000, 0x200A),
        (0x2028, 0x2029),
        (0x202F, 0x202F),
        (0x205F, 0x205F),
        (0x3000, 0x3000),
        (0xFEFF, 0xFEFF),
    ]
}

/// Complement of sorted disjoint `ranges` within `0..=max`.
fn complement_ranges(ranges: &[(u32, u32)], max: u32) -> Vec<(u32, u32)> {
    let mut out = Vec::new();
    let mut cursor = 0u32;
    for &(lo, hi) in ranges {
        if lo > cursor {
            out.push((cursor, lo - 1));
        }
        cursor = cursor.max(hi.saturating_add(1));
    }
    if cursor <= max {
        out.push((cursor, max));
    }
    out
}

const WORD_RANGES: [(u32, u32); 4] = [(48, 57), (65, 90), (95, 95), (97, 122)];

/// One item inside a `[...]` class: a single scalar or an escape set
/// (`\d`, `\w`, `\s` and negations expand to range lists).
pub(super) enum ClassAtom {
    Single(u32),
    Ranges(Vec<(u32, u32)>),
}

/// One class atom from `units` at `pos` (escape-aware): a single scalar,
/// or the range list of a `\d`/`\w`/`\s` escape (negations complement
/// within `0..=max_unit`).
pub(super) fn class_atom(units: &[u32], pos: &mut usize, max_unit: u32) -> Option<ClassAtom> {
    let unit = *units.get(*pos)?;
    *pos += 1;
    if unit != u32::from('\\') {
        return Some(ClassAtom::Single(unit));
    }
    let escaped = *units.get(*pos)?;
    *pos += 1;
    Some(match escaped {
        x if x == u32::from('d') => ClassAtom::Ranges(vec![(48, 57)]),
        x if x == u32::from('D') => ClassAtom::Ranges(complement_ranges(&[(48, 57)], max_unit)),
        x if x == u32::from('w') => ClassAtom::Ranges(WORD_RANGES.to_vec()),
        x if x == u32::from('W') => ClassAtom::Ranges(complement_ranges(&WORD_RANGES, max_unit)),
        x if x == u32::from('s') => ClassAtom::Ranges(space_ranges()),
        x if x == u32::from('S') => ClassAtom::Ranges(complement_ranges(&space_ranges(), max_unit)),
        x if x == u32::from('n') => ClassAtom::Single(10),
        x if x == u32::from('r') => ClassAtom::Single(13),
        x if x == u32::from('t') => ClassAtom::Single(9),
        x if x == u32::from('b') => ClassAtom::Single(8),
        x if x == u32::from('0') => ClassAtom::Single(0),
        other => ClassAtom::Single(other),
    })
}

/// Capture names by capture index decoded from raw domain units
/// (code points with `unicode`, UTF-16 units without).
pub(super) fn group_names(names: &[Option<Vec<u32>>], unicode: bool) -> Vec<Option<String>> {
    names
        .iter()
        .map(|name| {
            name.as_ref().map(|units| {
                if unicode {
                    units.iter().filter_map(|&u| char::from_u32(u)).collect()
                } else {
                    let wide: Vec<u16> = units.iter().map(|&u| u as u16).collect();
                    String::from_utf16_lossy(&wide)
                }
            })
        })
        .collect()
}
