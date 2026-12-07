//! Backtracking VM for the ECMA-262 §22.2 subset (see [`super`]).

use super::*;

fn class_contains(ranges: &[(char, char)], value: char, case_insensitive: bool) -> bool {
    let mut candidates = vec![value];
    if case_insensitive {
        candidates.extend(value.to_lowercase());
        candidates.extend(value.to_uppercase());
    }
    candidates.into_iter().any(|candidate| {
        ranges
            .iter()
            .any(|(start, end)| *start <= candidate && candidate <= *end)
    })
}

fn is_word(char: char) -> bool {
    char.is_ascii_alphanumeric() || char == '_'
}

impl Program {
    /// Runs the program from `start`; `subprograms` is the pattern-wide table
    /// shared by lookahead bodies (their indices are global).
    pub(super) fn run(
        &self,
        input: &[char],
        start: usize,
        case_insensitive: bool,
        groups: usize,
        subprograms: &[Program],
    ) -> Option<Groups> {
        let mut captures = vec![usize::MAX; groups * 2 + 2];
        let mut stack: Vec<(usize, usize, Vec<usize>)> = Vec::new();
        let mut pc = 0;
        let mut pos = start;
        // A quantifier whose body matches empty loops forever without this
        // bound: the split keeps pushing the same (pc, pos) state. Bailing out
        // is the documented anti-DoS behaviour, like the interpreter budget.
        let mut steps = 0usize;
        const MAX_STEPS: usize = 1_000_000;
        // Memoization of visited (pc, position) states: a state reached twice
        // can only repeat work (an empty quantifier body loops forever without
        // this). Captures never influence matching - there are no
        // backreferences - so pruning a repeated state cannot lose a match.
        let mut visited = std::collections::HashSet::new();
        'run: loop {
            steps += 1;
            if steps > MAX_STEPS {
                return None;
            }
            if !visited.insert((pc, pos)) {
                let (next_pc, next_pos, next_captures) = stack.pop()?;
                pc = next_pc;
                pos = next_pos;
                captures = next_captures;
                continue 'run;
            }
            let instruction = self.code.get(pc)?;
            match instruction {
                Inst::Char(expected) => {
                    if let Some(actual) = input.get(pos) {
                        let matched = if case_insensitive {
                            actual.to_lowercase().eq(expected.to_lowercase())
                        } else {
                            actual == expected
                        };
                        if matched {
                            pos += 1;
                            pc += 1;
                            continue 'run;
                        }
                    }
                }
                Inst::Any => {
                    if input.get(pos).is_some_and(|char| *char != '\n') {
                        pos += 1;
                        pc += 1;
                        continue 'run;
                    }
                }
                Inst::Class(ranges, negate) => {
                    if let Some(actual) = input.get(pos)
                        && class_contains(ranges, *actual, case_insensitive) != *negate
                    {
                        pos += 1;
                        pc += 1;
                        continue 'run;
                    }
                }
                Inst::Start => {
                    if pos == 0 {
                        pc += 1;
                        continue 'run;
                    }
                }
                Inst::End => {
                    if pos == input.len() {
                        pc += 1;
                        continue 'run;
                    }
                }
                Inst::WordBoundary(expected) => {
                    let before = pos > 0 && is_word(input[pos - 1]);
                    let after = input.get(pos).is_some_and(|char| is_word(*char));
                    if (before != after) == *expected {
                        pc += 1;
                        continue 'run;
                    }
                }
                Inst::Save(slot) => {
                    if let Some(capture) = captures.get_mut(*slot) {
                        *capture = pos;
                    }
                    pc += 1;
                    continue 'run;
                }
                Inst::Split(first, second) => {
                    stack.push((*second, pos, captures.clone()));
                    pc = *first;
                    continue 'run;
                }
                Inst::Jump(target) => {
                    pc = *target;
                    continue 'run;
                }
                Inst::Lookahead(index, positive) => {
                    let matched = subprograms.get(*index).is_some_and(|program| {
                        program
                            .run(&input[pos..], 0, case_insensitive, 0, subprograms)
                            .is_some()
                    });
                    if matched == *positive {
                        pc += 1;
                        continue 'run;
                    }
                }
                Inst::Match => {
                    let mut result = Vec::with_capacity(groups + 1);
                    for group in 0..=groups {
                        let start = captures[group * 2];
                        let end = captures[group * 2 + 1];
                        result.push(if start == usize::MAX || end == usize::MAX {
                            None
                        } else {
                            Some((start, end))
                        });
                    }
                    return Some(result);
                }
            }
            let (next_pc, next_pos, next_captures) = stack.pop()?;
            pc = next_pc;
            pos = next_pos;
            captures = next_captures;
        }
    }
}
