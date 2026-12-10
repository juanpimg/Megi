//! Lexical scan of ES module source for the text preprocessor (`transform_module`).
//!
//! `transform_module` lifts `import`/`export` declarations out of a module and evaluates the
//! remainder as a classic script, so it has to know where each top-level statement starts
//! and ends. Two things it cannot do naively:
//!
//! * split lines — a minified bundle is one multi-megabyte line, and a template literal may
//!   span several lines, so the rest of a line can be *inside* a template and its `;` is not
//!   a statement terminator (ECMA-262 §12.8.6);
//! * ignore literals — a `;` inside a string, a regex literal or a comment is not a boundary
//!   (ECMA-262 §12.4, §12.9), and a `{` inside a regex literal is not a brace.
//!
//! One pass over the bytes marks which bytes are code and records the statement ends: a `;`
//! or a line terminator at bracket depth 0, outside every literal and outside a template
//! substitution (the ASI positions of ECMA-262 §12.6). A level-0 line terminator is only a
//! boundary where automatic semicolon insertion applies (ECMA-262 §12.10): the subset of
//! ASI this scanner implements, and its known limits, are documented in [`asi`]. A line
//! break that continues the statement — including one followed by a comment and then a
//! continuation token such as `,` — is not a boundary (#2246).
//!
//! Regex-versus-division is guessed from the previous token; a mis-guessed regex can only
//! mask code up to the end of its line, and that spot is documented as a heuristic limit
//! rather than a parser.
//!
//! The same pass also lets the preprocessor rewrite the `import.meta` meta-property
//! (ECMA-262 §13.3.12) wherever the grammar allows it, without touching the identical text
//! inside a string or a comment.

mod asi;
mod comma_break;

pub(crate) use comma_break::join_line_breaks_before_commas;

/// Keywords after which a `/` starts a regular expression literal, not a division.
const REGEX_KEYWORDS: &[&[u8]] = &[
    b"return",
    b"typeof",
    b"instanceof",
    b"in",
    b"of",
    b"new",
    b"delete",
    b"void",
    b"yield",
    b"await",
    b"case",
    b"throw",
    b"do",
    b"else",
];

const fn is_ident_start(byte: u8) -> bool {
    byte.is_ascii_alphabetic() || byte == b'_' || byte == b'$' || byte >= 0x80
}

const fn is_ident_continue(byte: u8) -> bool {
    is_ident_start(byte) || byte.is_ascii_digit()
}

const fn is_whitespace(byte: u8) -> bool {
    matches!(byte, b' ' | b'\t' | b'\n' | b'\r' | 0x0b | 0x0c)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    Code,
    Single,
    Double,
    Template,
    LineComment,
    BlockComment,
    Regex,
    RegexClass,
}

/// Which bytes are executable code, and where the top-level statements end.
struct Scan {
    code: Vec<bool>,
    ends: Vec<usize>,
    /// Comment spans as `(start, end, is_block)`; `end` is exclusive, and for a line
    /// comment it is the index of the terminating line feed.
    comments: Vec<(usize, usize, bool)>,
}

impl Scan {
    fn is_code(&self, index: usize) -> bool {
        self.code.get(index).copied().unwrap_or(false)
    }
}

fn scan(source: &str) -> Scan {
    let src = source.as_bytes();
    let mut code = vec![false; src.len()];
    let mut ends = Vec::new();
    let mut comments: Vec<(usize, usize, bool)> = Vec::new();
    let mut comment_start: Option<usize> = None;
    let mut mode = Mode::Code;
    let mut pos = 0usize;
    let mut paren = 0usize;
    let mut bracket = 0usize;
    let mut brace = 0usize;
    let mut template_braces: Vec<usize> = Vec::new();
    let mut start = 0usize;
    let mut prev: Option<u8> = None;
    let mut prev_prev: Option<u8> = None;
    let mut word: Option<(usize, usize)> = None;
    // Whether the last significant token can end a statement; a line terminator after a
    // token that cannot (a binary operator, `const`, an opening bracket, …) is not a
    // boundary (ECMA-262 §12.10).
    let mut prev_ends = true;
    while pos < src.len() {
        let byte = src[pos];
        let top_level = paren == 0 && bracket == 0 && brace == 0 && template_braces.is_empty();
        match mode {
            Mode::Code => {
                let next = src.get(pos + 1).copied();
                if byte == b'/' && next == Some(b'/') {
                    comment_start = Some(pos);
                    mode = Mode::LineComment;
                    pos += 1;
                    continue;
                }
                if byte == b'/' && next == Some(b'*') {
                    comment_start = Some(pos);
                    mode = Mode::BlockComment;
                    pos += 1;
                    continue;
                }
                if byte == b'/' && regex_allowed(prev, prev_prev, word.map(|(s, e)| &src[s..e])) {
                    mode = Mode::Regex;
                    pos += 1;
                    continue;
                }
                if matches!(byte, b'\'' | b'"' | b'`') {
                    mode = match byte {
                        b'\'' => Mode::Single,
                        b'"' => Mode::Double,
                        _ => Mode::Template,
                    };
                    pos += 1;
                    continue;
                }
                if is_ident_start(byte) {
                    let word_start = pos;
                    while pos < src.len() && is_ident_continue(src[pos]) {
                        code[pos] = true;
                        pos += 1;
                    }
                    word = Some((word_start, pos));
                    prev_ends = !asi::keyword_continues(&src[word_start..pos]);
                    prev_prev = prev;
                    prev = Some(src[pos - 1]);
                    continue;
                }
                code[pos] = true;
                if pos > 0 && top_level {
                    if byte == b';' {
                        ends.push(pos + 1);
                        start = pos + 1;
                    } else if byte == b'\n' && prev_ends && !asi::continues_expression(src, pos + 1)
                    {
                        ends.push(pos);
                        start = pos + 1;
                    }
                }
                match byte {
                    b'(' => paren += 1,
                    b')' => paren = paren.saturating_sub(1),
                    b'[' => bracket += 1,
                    b']' => bracket = bracket.saturating_sub(1),
                    b'{' => brace += 1,
                    b'}' => {
                        if template_braces.last() == Some(&brace) {
                            template_braces.pop();
                            // The `}` only closes a `${`: template text resumes.
                            mode = Mode::Template;
                        } else {
                            brace = brace.saturating_sub(1);
                        }
                    }
                    _ => {}
                }
                if !is_whitespace(byte) {
                    prev_ends = token_ends_statement(byte, prev);
                    prev_prev = prev;
                    prev = Some(byte);
                    word = None;
                }
                pos += 1;
            }
            Mode::Template => {
                if byte == b'\\' {
                    pos = (pos + 2).min(src.len());
                } else if byte == b'`' {
                    mode = Mode::Code;
                    // A template literal is a complete expression.
                    prev_ends = true;
                    pos += 1;
                } else if byte == b'$' && src.get(pos + 1) == Some(&b'{') {
                    template_braces.push(brace);
                    mode = Mode::Code;
                    pos += 2;
                } else {
                    pos += 1;
                }
            }
            Mode::Single | Mode::Double => {
                let quote = if mode == Mode::Single { b'\'' } else { b'"' };
                if byte == b'\\' {
                    pos = (pos + 2).min(src.len());
                } else if byte == quote {
                    mode = Mode::Code;
                    // A string literal is a complete expression.
                    prev_ends = true;
                    pos += 1;
                } else if byte == b'\n' {
                    // Unterminated string: the statement ends at the line terminator.
                    mode = Mode::Code;
                } else {
                    pos += 1;
                }
            }
            Mode::LineComment => {
                if byte == b'\n' {
                    if let Some(start) = comment_start.take() {
                        comments.push((start, pos, false));
                    }
                    if top_level && prev_ends && !asi::continues_expression(src, pos + 1) {
                        ends.push(pos);
                        start = pos + 1;
                    }
                    mode = Mode::Code;
                }
                pos += 1;
            }
            Mode::BlockComment => {
                if byte == b'*' && src.get(pos + 1) == Some(&b'/') {
                    if let Some(start) = comment_start.take() {
                        comments.push((start, pos + 2, true));
                    }
                    mode = Mode::Code;
                    pos += 2;
                } else {
                    pos += 1;
                }
            }
            Mode::Regex => {
                if byte == b'\\' {
                    pos = (pos + 2).min(src.len());
                } else if byte == b'[' {
                    mode = Mode::RegexClass;
                    pos += 1;
                } else if byte == b'/' {
                    pos += 1;
                    while pos < src.len() && is_ident_continue(src[pos]) {
                        pos += 1;
                    }
                    mode = Mode::Code;
                    // A regex literal is a complete expression.
                    prev_ends = true;
                } else if byte == b'\n' {
                    // Not a regex after all (mis-guessed division): resume code.
                    mode = Mode::Code;
                    pos += 1;
                } else {
                    pos += 1;
                }
            }
            Mode::RegexClass => {
                if byte == b'\\' {
                    pos = (pos + 2).min(src.len());
                } else if byte == b']' {
                    mode = Mode::Regex;
                    pos += 1;
                } else if byte == b'\n' {
                    mode = Mode::Code;
                    pos += 1;
                } else {
                    pos += 1;
                }
            }
        }
    }
    if start < src.len() {
        ends.push(src.len());
    }
    Scan {
        code,
        ends,
        comments,
    }
}

fn regex_allowed(prev: Option<u8>, prev_prev: Option<u8>, word: Option<&[u8]>) -> bool {
    let Some(byte) = prev else {
        return true;
    };
    if is_ident_continue(byte) {
        return word.is_some_and(|word| REGEX_KEYWORDS.contains(&word));
    }
    match byte {
        b')' | b']' | b'}' | b'.' => false,
        b'+' => prev_prev != Some(b'+'),
        b'-' => prev_prev != Some(b'-'),
        _ => true,
    }
}

/// Whether a single-byte token can end a statement, for the ASI check at a line
/// terminator (ECMA-262 §12.10). `prev` is the previous token byte, used to recognise the
/// postfix `++`/`--` restricted productions.
fn token_ends_statement(byte: u8, prev: Option<u8>) -> bool {
    match byte {
        b')' | b']' | b'}' | b';' => true,
        // `a++` ends the statement; a lone binary `+` cannot.
        b'+' | b'-' => prev == Some(byte),
        b',' | b':' | b'?' | b'.' | b'=' | b'(' | b'[' | b'{' | b'*' | b'%' | b'&' | b'|'
        | b'^' | b'!' | b'~' | b'<' | b'>' | b'/' => false,
        _ => true,
    }
}

/// Top-level statements of `source`, in order.
pub(crate) fn statements(source: &str) -> Vec<&str> {
    let scan = scan(source);
    let mut out = Vec::new();
    let mut start = 0usize;
    for end in scan.ends {
        let end = end.min(source.len());
        if end > start && !source[start..end].trim().is_empty() {
            out.push(&source[start..end]);
        }
        start = end;
    }
    if start < source.len() && !source[start..].trim().is_empty() {
        out.push(&source[start..]);
    }
    out
}

/// Replaces the `import.meta` meta-property (ECMA-262 §13.3.12) — including the whitespace
/// the grammar allows around the dot — with the prelude binding that carries the host's
/// import-meta object. Text inside strings, templates, regexes and comments is left alone.
#[expect(dead_code, reason = "import.meta rewriting lands with dynamic imports")]
pub(crate) fn rewrite_import_meta(source: &str) -> String {
    let scan = scan(source);
    let src = source.as_bytes();
    let mut out = String::with_capacity(source.len());
    let mut emitted = 0usize;
    let mut pos = 0usize;
    while pos < src.len() {
        if !scan.is_code(pos) || !source[pos..].starts_with("import") {
            pos += 1;
            continue;
        }
        let previous = pos.checked_sub(1).filter(|index| scan.is_code(*index));
        if previous.is_some_and(|index| is_ident_continue(src[index]) || src[index] == b'.') {
            pos += 1;
            continue;
        }
        let Some(meta_end) = import_meta_end(src, pos + "import".len()) else {
            pos += 1;
            continue;
        };
        out.push_str(&source[emitted..pos]);
        out.push_str("__megi_import_meta");
        emitted = meta_end;
        pos = meta_end;
        continue;
    }
    out.push_str(&source[emitted..]);
    out
}

/// End offset of `import` + trivia + `.` + trivia + `meta` starting at `from`.
#[expect(dead_code, reason = "import.meta rewriting lands with dynamic imports")]
fn import_meta_end(src: &[u8], from: usize) -> Option<usize> {
    let mut index = from;
    while src.get(index).is_some_and(|byte| is_whitespace(*byte)) {
        index += 1;
    }
    if src.get(index) != Some(&b'.') {
        return None;
    }
    index += 1;
    while src.get(index).is_some_and(|byte| is_whitespace(*byte)) {
        index += 1;
    }
    if !src.get(index..)?.starts_with(b"meta") {
        return None;
    }
    let end = index + "meta".len();
    if src.get(end).is_some_and(|byte| is_ident_continue(*byte)) {
        return None;
    }
    Some(end)
}

/// Replaces the contents of strings, template literals, regex literals and comments with
/// spaces, preserving byte length and newlines. Textual module scans then only see
/// executable code, so `await` or `import(` inside one of them cannot be misdetected (#1145).
#[expect(dead_code, reason = "dynamic import rewriting lands next")]
pub(crate) fn mask_js_literals(source: &str) -> String {
    let scan = scan(source);
    let mut bytes = source.as_bytes().to_vec();
    for (index, is_code) in scan.code.iter().enumerate() {
        if !*is_code && bytes[index] != b'\n' {
            bytes[index] = b' ';
        }
    }
    // Every replaced byte is ASCII, so masking cannot break UTF-8 sequences.
    String::from_utf8(bytes).expect("masking preserves UTF-8")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn template_that_spans_lines_does_not_hide_the_next_statement() {
        let source = "const t = `a\nb`;export const x = 1;";
        assert_eq!(
            statements(source),
            vec!["const t = `a\nb`;", "export const x = 1;"]
        );
    }

    #[test]
    fn semicolon_inside_a_string_or_regex_is_not_a_boundary() {
        assert_eq!(statements("a(';');b();"), vec!["a(';');", "b();"]);
        assert_eq!(statements("x=/[;{]/;y=1;"), vec!["x=/[;{]/;", "y=1;"]);
    }

    #[test]
    fn import_meta_is_rewritten_only_in_code() {
        let source = "const a = import . meta . url;\nconst b = \"import.meta\";";
        assert_eq!(
            rewrite_import_meta(source),
            "const a = __megi_import_meta . url;\nconst b = \"import.meta\";"
        );
    }

    #[test]
    fn asi_keeps_a_declaration_together_across_a_license_comment() {
        // #2246: a minified bundle ends one declarator with `})(t):t`, then a license
        // comment, then the next declarator starts with `,`. The line break before the
        // comment is not a statement boundary because the `,` continues the declaration.
        let source = "const a=1,b={x:2}\n/**\n * @license\n */,{x:c}=b;";
        assert_eq!(statements(source), vec![source]);
    }

    #[test]
    fn asi_keeps_a_statement_together_after_a_binary_operator() {
        // A line break after a binary operator cannot end the statement.
        assert_eq!(statements("let x = 1 +\n2;"), vec!["let x = 1 +\n2;"]);
    }

    #[test]
    fn asi_still_splits_complete_statements() {
        // The newline after a complete expression is an ASI point. The second slice keeps
        // its leading newline: `statements` splits at the terminator byte.
        assert_eq!(statements("a=1\nb=2"), vec!["a=1", "\nb=2"]);
    }

    #[test]
    fn masking_keeps_length_and_newlines() {
        let source = "a='x';\n// c\nb=/[;]/;";
        let masked = mask_js_literals(source);
        assert_eq!(masked.len(), source.len());
        assert_eq!(masked.matches('\n').count(), 2);
        assert!(!masked.contains("'x'"), "{masked:?}");
        assert!(masked.contains("b="), "{masked:?}");
    }
}
