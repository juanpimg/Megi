//! ECMA-262 §22.2 regexp subset: a backtracking matcher with capture groups.
//!
//! The pattern is compiled to a small instruction program and run by a
//! depth-first VM with an explicit backtrack stack, so quantifiers, alternation
//! and lookaheads share one engine. Supported syntax: literals, `.`, character
//! classes (ranges and `\d \w \s` families), escapes (`\n \t \r \f \v \0 \xHH
//! \uHHHH`), capturing and `(?:` groups, `(?=`/`(?!` lookaheads, `^ $`, `\b/\B`,
//! alternation `|`, greedy/lazy `* + ? {n} {n,} {n,m}`, and the `g`/`i` flags.
//! Not supported: backreferences, named groups, unicode property escapes.

/// One span of a match: group 0 is the whole match, groups 1.. are captures.
pub type Groups = Vec<Option<(usize, usize)>>;

#[derive(Clone, Debug)]
enum Inst {
    Char(char),
    Any,
    Class(Vec<(char, char)>, bool),
    Start,
    End,
    WordBoundary(bool),
    Save(usize),
    Split(usize, usize),
    Jump(usize),
    /// Run sub-program `index` at the current position (zero width).
    Lookahead(usize, bool),
    Match,
}

#[derive(Clone, Debug, Default)]
struct Program {
    code: Vec<Inst>,
}

/// A successful match of one pattern against an input.
#[derive(Clone, Debug)]
pub struct RegexMatch {
    /// Span and captures in character indices; `None` for non-participating groups.
    ///
    /// Read by the tests today and by the `String.match`/`exec` result array once
    /// that is wired into the interpreter.
    #[allow(dead_code)]
    pub groups: Groups,
}

mod parser;
mod vm;

/// One compiled pattern: its program, lookahead sub-programs and group count.
struct Compiled {
    program: Program,
    subprograms: Vec<Program>,
    groups: usize,
}

fn compile(pattern: &str) -> Option<Compiled> {
    let (body, subprograms, groups) = parser::parse(pattern)?;
    let mut code = vec![Inst::Save(0)];
    // The body was assembled with targets relative to its own start; the
    // leading Save(0) shifts every instruction by one.
    parser::append_relocated(&mut code, body);
    code.push(Inst::Save(1));
    code.push(Inst::Match);
    Some(Compiled {
        program: Program { code },
        subprograms,
        groups,
    })
}

/// ECMA-262 §22.2.2.2 `RegExpBuiltinExec` subset: leftmost match at or after
/// `start` (character index), with capture spans.
pub fn exec(pattern: &str, flags: &str, input: &str, start: usize) -> Option<RegexMatch> {
    let case_insensitive = flags.contains('i');
    let compiled = compile(pattern)?;
    let chars: Vec<char> = input.chars().collect();
    let start = start.min(chars.len());
    for position in start..=chars.len() {
        if let Some(groups) = compiled.program.run(
            &chars,
            position,
            case_insensitive,
            compiled.groups,
            &compiled.subprograms,
        ) {
            return Some(RegexMatch { groups });
        }
    }
    None
}

/// ECMA-262 §22.2.6.8 `RegExp.prototype.test` subset.
pub fn test(pattern: &str, flags: &str, input: &str) -> bool {
    exec(pattern, flags, input, 0).is_some()
}

#[cfg(test)]
mod tests;
