//! Joins the line terminators that Boa's parser rejects in front of a comma (#2246).
//!
//! ECMA-262 §12.10 never inserts a semicolon before a `,`, so a line terminator in
//! front of one is insignificant trivia. Boa, however, rejects a line terminator
//! before `,` inside a `const`/`let` declaration with `unexpected token ','`, even
//! when the break sits inside a comment. Minified bundles put the license header of
//! a dependency between two declarators, which triggers it:
//!
//! ```text
//! const t = …, e = …)(t) : t
//! /**
//!  * @license
//!  */, { is: …, defineProperty: … } = Object…
//! ```
//!
//! Rewriting those line terminators to spaces keeps the token stream intact,
//! because a `,` can never start a statement, so the line break cannot be an ASI
//! boundary. Strings, template literals and regex literals are left untouched.

use super::{is_whitespace, scan};

/// Replaces every line terminator that is followed by a `,` (through whitespace and
/// comments) with a space.
///
/// Line terminators inside a block comment that leads to a `,` are flattened too,
/// and a line comment that leads to a `,` is replaced by spaces, because joining the
/// lines would otherwise let the comment swallow the comma.
pub(crate) fn join_line_breaks_before_commas(source: &str) -> String {
    let scan = scan(source);
    let src = source.as_bytes();
    let mut out = src.to_vec();
    for (index, byte) in src.iter().enumerate() {
        if *byte != b'\n' {
            continue;
        }
        if scan
            .comments
            .iter()
            .any(|&(start, end, block)| !block && start < index && index + 1 == end)
        {
            // The terminator of a line comment; handled by the comment pass below.
            continue;
        }
        if next_significant(&scan, src, index + 1) == Some(b',') {
            out[index] = b' ';
        }
    }
    for &(start, end, block) in &scan.comments {
        if next_significant(&scan, src, end) != Some(b',') {
            continue;
        }
        let stop = if block { end } else { end + 1 }.min(out.len());
        for slot in &mut out[start..stop] {
            if !block || *slot == b'\n' {
                *slot = b' ';
            }
        }
    }
    match String::from_utf8(out) {
        Ok(text) => text,
        Err(_) => source.to_string(),
    }
}

/// Returns the first byte at or after `from` that is neither whitespace nor part of a
/// comment, or a sentinel for text inside a literal (which can never be a `,` token).
fn next_significant(scan: &super::Scan, src: &[u8], mut pos: usize) -> Option<u8> {
    while pos < src.len() {
        let byte = src[pos];
        if is_whitespace(byte) {
            pos += 1;
            continue;
        }
        if let Some(&(_, end, _)) = scan.comments.iter().find(|&&(start, _, _)| start == pos) {
            pos = end;
            continue;
        }
        if !scan.is_code(pos) {
            return Some(0);
        }
        return Some(byte);
    }
    None
}

#[cfg(test)]
mod tests {
    use super::join_line_breaks_before_commas;

    #[test]
    fn joins_the_license_comment_between_declarators() {
        let source = "const a=1,b={x:2}\n/**\n * @license\n */,{x:c}=b;";
        assert_eq!(
            join_line_breaks_before_commas(source),
            "const a=1,b={x:2} /**  * @license  */,{x:c}=b;"
        );
    }

    #[test]
    fn leaves_unrelated_line_breaks_alone() {
        assert_eq!(join_line_breaks_before_commas("a=1\nb=2"), "a=1\nb=2");
    }

    #[test]
    fn joins_a_break_that_directly_precedes_a_comma() {
        assert_eq!(join_line_breaks_before_commas("a=1\n,b=2"), "a=1 ,b=2");
    }

    #[test]
    fn removes_a_line_comment_that_precedes_a_comma() {
        let source = "const a=1 // note\n,b=2;";
        assert_eq!(
            join_line_breaks_before_commas(source),
            "const a=1         ,b=2;"
        );
    }

    #[test]
    fn keeps_template_literal_line_breaks() {
        let source = "const a=`x\ny`\n,b=1;";
        assert_eq!(
            join_line_breaks_before_commas(source),
            "const a=`x\ny` ,b=1;"
        );
    }

    #[test]
    fn leaves_a_comment_without_a_comma_alone() {
        let source = "a=1\n/**\n * doc\n */\nb=2";
        assert_eq!(join_line_breaks_before_commas(source), source);
    }
}
