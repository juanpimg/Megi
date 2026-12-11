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

/// Match context threaded through the matcher: flags, evaluation
/// direction (`rev` for lookbehind bodies, ECMA-262 §22.2.2.6.4) and
/// the per-find step budget.
pub(super) struct Ctx<'a> {
    pub(super) flags: Flags,
    pub(super) rev: bool,
    pub(super) budget: &'a mut u32,
}

/// Term at `step` in evaluation order (right-to-left when `rev`).
fn term_at(terms: &[Term], step: usize, rev: bool) -> Option<&Term> {
    if rev {
        terms.get(terms.len().checked_sub(step + 1)?)
    } else {
        terms.get(step)
    }
}

pub(super) fn match_alt(
    branches: &[Vec<Term>],
    text: &[u32],
    pos: usize,
    caps: &mut Caps,
    ctx: &mut Ctx<'_>,
) -> Option<usize> {
    // Reversed evaluation (lookbehind) tries alternation branches in
    // reverse order (ECMA-262 §22.2.2.6.4).
    let ordered: Vec<&Vec<Term>> = if ctx.rev {
        branches.iter().rev().collect()
    } else {
        branches.iter().collect()
    };
    for branch in ordered {
        let snapshot = caps.clone();
        if let Some(end) = match_terms(branch, 0, text, pos, caps, ctx) {
            return Some(end);
        }
        *caps = snapshot;
    }
    None
}

fn match_terms(
    terms: &[Term],
    step: usize,
    text: &[u32],
    pos: usize,
    caps: &mut Caps,
    ctx: &mut Ctx<'_>,
) -> Option<usize> {
    if !spend(ctx.budget) {
        return None;
    }
    let Some(term) = term_at(terms, step, ctx.rev) else {
        return Some(pos);
    };
    match &term.node {
        Node::Atom(kind) => {
            let mut count = 0u32;
            if ctx.rev {
                while (count as usize) < pos
                    && accepts(kind, text[pos - 1 - count as usize], ctx.flags.ignore_case)
                {
                    count += 1;
                }
            } else {
                while (pos as u32 + count) < text.len() as u32
                    && accepts(kind, text[pos + count as usize], ctx.flags.ignore_case)
                {
                    count += 1;
                }
            }
            if count < term.quant.min {
                return None;
            }
            let maxrep = term.quant.max.map_or(count, |m| m.min(count));
            let mut used_values: Vec<u32> = (term.quant.min..=maxrep).collect();
            if term.quant.greedy {
                used_values.reverse();
            }
            for used in used_values {
                let next = if ctx.rev {
                    pos - used as usize
                } else {
                    pos + used as usize
                };
                if let Some(end) = match_terms(terms, step + 1, text, next, caps, ctx) {
                    return Some(end);
                }
            }
            None
        }
        // Assertions go through the repetition driver too: quantified
        // anchors/boundaries/lookarounds repeat their zero-width check
        // (ECMA-262 §22.2.2.5.2.2), so `^*` is optional and `(?=a)+`
        // still requires the assertion once.
        Node::AnchorStart
        | Node::AnchorEnd
        | Node::WordBoundary(_)
        | Node::Lookahead { .. }
        | Node::Backref(_)
        | Node::Group { .. } => match_repeat(terms, step, text, pos, caps, 0, ctx),
    }
}

#[allow(clippy::too_many_arguments)]
fn match_repeat(
    terms: &[Term],
    step: usize,
    text: &[u32],
    pos: usize,
    caps: &mut Caps,
    count: u32,
    ctx: &mut Ctx<'_>,
) -> Option<usize> {
    if !spend(ctx.budget) {
        return None;
    }
    let term = term_at(terms, step, ctx.rev)?;
    let can_more = term.quant.max.is_none_or(|max| count < max);
    let satisfied = count >= term.quant.min;
    if term.quant.greedy {
        if can_more && let Some(end) = match_more(terms, step, text, pos, caps, count, ctx) {
            return Some(end);
        }
        if satisfied {
            return match_terms(terms, step + 1, text, pos, caps, ctx);
        }
        None
    } else {
        if satisfied && let Some(end) = match_terms(terms, step + 1, text, pos, caps, ctx) {
            return Some(end);
        }
        if can_more {
            return match_more(terms, step, text, pos, caps, count, ctx);
        }
        None
    }
}

/// One more iteration of a quantified group/backref term, then the rest of
/// the repetition. Restores captures on any failure path.
#[allow(clippy::too_many_arguments)]
fn match_more(
    terms: &[Term],
    step: usize,
    text: &[u32],
    pos: usize,
    caps: &mut Caps,
    count: u32,
    ctx: &mut Ctx<'_>,
) -> Option<usize> {
    let snapshot = caps.clone();
    let term = term_at(terms, step, ctx.rev)?;
    let result = match match_node_once(&term.node, text, pos, caps, ctx) {
        Some(end) if end != pos => match_repeat(terms, step, text, end, caps, count + 1, ctx),
        Some(_) => {
            // Zero-width iteration: repeating further cannot progress.
            if count + 1 >= term.quant.min {
                match_terms(terms, step + 1, text, pos, caps, ctx)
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

/// Evaluates a lookahead (`behind == false`, anchored at `pos`, forward)
/// or a lookbehind (`behind == true`, ECMA-262 §22.2.2.6.4 reversed
/// evaluation from `pos` leftwards, including reversed backreference
/// comparison). Positive assertions keep their captures; negative
/// ones restore them.
fn eval_lookaround(
    branches: &[Vec<Term>],
    negated: bool,
    behind: bool,
    text: &[u32],
    pos: usize,
    caps: &mut Caps,
    ctx: &mut Ctx<'_>,
) -> bool {
    let mut inner = Ctx {
        flags: ctx.flags,
        rev: behind,
        budget: &mut *ctx.budget,
    };
    let snapshot = caps.clone();
    let matched = match_alt(branches, text, pos, caps, &mut inner).is_some();
    if negated {
        *caps = snapshot;
        !matched
    } else {
        matched
    }
}

fn match_node_once(
    node: &Node,
    text: &[u32],
    pos: usize,
    caps: &mut Caps,
    ctx: &mut Ctx<'_>,
) -> Option<usize> {
    match node {
        Node::Backref(n) => {
            let captured = caps.get(*n).copied().flatten();
            let Some((start, end)) = captured else {
                return Some(pos);
            };
            let len = end - start;
            let source = &text[start..end];
            if ctx.rev {
                // Reversed AtomEscape (§22.2.2.6.4): the segment ending at
                // `pos` must equal the capture read backwards.
                let from = pos.checked_sub(len)?;
                let target = text.get(from..pos)?;
                let equal = if ctx.flags.ignore_case {
                    target
                        .iter()
                        .rev()
                        .zip(source)
                        .all(|(&a, &b)| fold(a) == fold(b))
                } else {
                    target.iter().rev().eq(source.iter())
                };
                return equal.then_some(from);
            }
            let target = text.get(pos..pos + len)?;
            let equal = if ctx.flags.ignore_case {
                target.iter().zip(source).all(|(&a, &b)| fold(a) == fold(b))
            } else {
                target == source
            };
            equal.then_some(pos + len)
        }
        Node::Group { capture, branches } => {
            let ordered: Vec<&Vec<Term>> = if ctx.rev {
                branches.iter().rev().collect()
            } else {
                branches.iter().collect()
            };
            for branch in ordered {
                let snapshot = caps.clone();
                if let Some(end) = match_terms(branch, 0, text, pos, caps, ctx) {
                    if let Some(index) = capture
                        && let Some(slot) = caps.get_mut(*index)
                    {
                        *slot = Some(if ctx.rev { (end, pos) } else { (pos, end) });
                    }
                    return Some(end);
                }
                *caps = snapshot;
            }
            None
        }
        Node::AnchorStart => {
            // In reversed evaluation ^ checks like $ forward and vice versa.
            let ok = if ctx.rev {
                pos == text.len()
                    || (ctx.flags.multiline && pos < text.len() && is_line_terminator(text[pos]))
            } else {
                pos == 0 || (ctx.flags.multiline && pos > 0 && is_line_terminator(text[pos - 1]))
            };
            ok.then_some(pos)
        }
        Node::AnchorEnd => {
            let ok = if ctx.rev {
                pos == 0 || (ctx.flags.multiline && pos > 0 && is_line_terminator(text[pos - 1]))
            } else {
                pos == text.len()
                    || (ctx.flags.multiline && pos < text.len() && is_line_terminator(text[pos]))
            };
            ok.then_some(pos)
        }
        Node::WordBoundary(want) => {
            let before = pos > 0 && is_word(text[pos - 1]);
            let after = pos < text.len() && is_word(text[pos]);
            ((before != after) == *want).then_some(pos)
        }
        Node::Lookahead {
            branches,
            negated,
            behind,
        } => eval_lookaround(branches, *negated, *behind, text, pos, caps, ctx).then_some(pos),
        _ => None,
    }
}

/// ECMA-262 §22.2.2.2.2 `\s` set (White_Space + line terminators), sorted.
pub(crate) fn space_ranges() -> Vec<(u32, u32)> {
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
