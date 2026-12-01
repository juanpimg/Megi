//! Approximate automatic semicolon insertion (ASI) for the module scanner.
//!
//! `transform_module` splits a module into top-level statements before evaluating the
//! remainder as a classic script, so the scanner in [`super`] has to know where a
//! statement ends. A `;` always ends one; a level-0 line terminator only does when the
//! grammar cannot continue the statement across it (ECMA-262 §12.10). Minified bundles
//! exploit the cases where it can: a declarator may end on one line, a license comment
//! may follow, and the next declarator may start with `,` after the comment (#2246):
//!
//! ```text
//! const t=...,e=...})(t):t
//! /**
//!  * @license
//!  */
//! ,{is:n,...}=Object...
//! ```
//!
//! Splitting at the first line terminator would leave `,{is:n,...}=Object...` as a
//! statement of its own, which is a syntax error in the evaluated script.
//!
//! Keeping the statement whole is not enough for Boa: its parser also rejects a line
//! terminator before `,` inside a `const`/`let` declaration, even when the declaration
//! is evaluated as one statement. [`super::comma_break`] therefore flattens those
//! breaks before the body reaches `eval_module`.
//!
//! # Supported subset
//!
//! Two questions decide a line terminator, not a full ASI implementation:
//!
//! * [`continues_expression`] — can the next significant token (whitespace and comments
//!   skipped) continue the expression? Continuation tokens are `,` `.` `=` `:` `?` `(`
//!   `[` `{` `)` `]` `}` `*` `%` `&` `|` `^` `<` `>` `/` and their compound forms.
//!   `++` and `--` do not continue: they are restricted productions, so a line
//!   terminator ends the statement (ECMA-262 §12.10).
//! * [`keyword_continues`] — is the previous word a keyword that needs a following token
//!   (`const`, `let`, `var`, `function`, `class`, `new`, `import`, `export`, the binary
//!   operators, …), so the line terminator cannot end the statement?
//!
//! # Known limits
//!
//! This is a heuristic for a preprocessor, not a parser. The reconstructed script keeps
//! every line terminator, so *merging* two statements is harmless: the JavaScript engine
//! applies the real grammar. A wrong *split* is what breaks evaluation, so the rules
//! above lean conservative:
//!
//! * a keyword used as an identifier (`let of = 1`) is treated as a continuation;
//! * the token after a line terminator is classified by its first byte, without
//!   tokenization or regex-versus-division analysis;
//! * restricted productions are not special-cased beyond `++`/`--`, and `return`,
//!   `throw`, `break`, `continue` and `yield` are treated as ordinary expression ends.
//!   They are invalid at the top level anyway, and splitting there matches real ASI.

/// Keywords that require a following token, so a line terminator after one cannot end
/// the statement (ECMA-262 §12.10: no semicolon is inserted where the grammar needs more).
const CONTINUATION_KEYWORDS: &[&[u8]] = &[
    b"as",
    b"await",
    b"case",
    b"catch",
    b"class",
    b"const",
    b"default",
    b"delete",
    b"do",
    b"else",
    b"export",
    b"extends",
    b"finally",
    b"for",
    b"from",
    b"function",
    b"if",
    b"import",
    b"in",
    b"instanceof",
    b"let",
    b"new",
    b"of",
    b"switch",
    b"try",
    b"typeof",
    b"var",
    b"void",
    b"while",
    b"with",
];

/// Whether the next significant token after `from` continues the expression.
///
/// Whitespace and comments are skipped; an unterminated block comment counts as trivia to
/// the end of the source. Returns `false` at end of input, where a line terminator is a
/// statement boundary.
pub(super) fn continues_expression(source: &[u8], from: usize) -> bool {
    let Some(index) = next_significant(source, from) else {
        return false;
    };
    match source[index] {
        b',' | b'.' | b'=' | b':' | b'?' | b'(' | b'[' | b'{' | b')' | b']' | b'}' | b'*'
        | b'%' | b'&' | b'|' | b'^' | b'<' | b'>' | b'/' => true,
        // `++`/`--` are restricted productions: a line terminator ends the statement.
        b'+' | b'-' => source.get(index + 1) != Some(&source[index]),
        _ => false,
    }
}

/// Whether `word` is a keyword that cannot end a statement.
pub(super) fn keyword_continues(word: &[u8]) -> bool {
    CONTINUATION_KEYWORDS.contains(&word)
}

/// Index of the first byte at or after `from` that is not whitespace or comment trivia.
fn next_significant(source: &[u8], from: usize) -> Option<usize> {
    let mut pos = from;
    while pos < source.len() {
        let byte = source[pos];
        if super::is_whitespace(byte) {
            pos += 1;
        } else if byte == b'/' && source.get(pos + 1) == Some(&b'/') {
            pos += 2;
            while pos < source.len() && source[pos] != b'\n' {
                pos += 1;
            }
        } else if byte == b'/' && source.get(pos + 1) == Some(&b'*') {
            pos += 2;
            while pos + 1 < source.len() && !(source[pos] == b'*' && source[pos + 1] == b'/') {
                pos += 1;
            }
            pos = (pos + 2).min(source.len());
        } else {
            return Some(pos);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn comment_between_declarators_continues_the_expression() {
        let source = b"x\n/**\n * @license\n */,{is:n}=Object";
        assert!(continues_expression(source, 2));
    }

    #[test]
    fn line_comment_is_skipped_before_classifying_the_token() {
        assert!(continues_expression(b"x\n// note\n,", 2));
        assert!(!continues_expression(b"x\n// note\nb", 2));
    }

    #[test]
    fn compound_operators_continue_but_postfix_increments_do_not() {
        assert!(continues_expression(b"a\n+=", 2));
        assert!(continues_expression(b"a\n**", 2));
        assert!(continues_expression(b"a\n?.", 2));
        assert!(!continues_expression(b"a\n++b", 2));
        assert!(!continues_expression(b"a\n--b", 2));
    }

    #[test]
    fn identifiers_and_literals_do_not_continue() {
        assert!(!continues_expression(b"a\nb", 2));
        assert!(!continues_expression(b"a\n42", 2));
        assert!(!continues_expression(b"a\n\"s\"", 2));
        assert!(!continues_expression(b"a", 2));
    }

    #[test]
    fn continuation_keywords_cannot_end_a_statement() {
        assert!(keyword_continues(b"const"));
        assert!(keyword_continues(b"export"));
        assert!(keyword_continues(b"default"));
        assert!(!keyword_continues(b"return"));
        assert!(!keyword_continues(b"identifier"));
    }
}
