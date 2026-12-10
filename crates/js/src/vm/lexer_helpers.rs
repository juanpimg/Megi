//! Lexer classification helpers (operand-end, regex-vs-division, ident).

use super::token::TokenKind;

pub(super) fn is_operand_end(kind: TokenKind) -> bool {
    matches!(
        kind,
        TokenKind::Ident
            | TokenKind::Number
            | TokenKind::String
            | TokenKind::Template
            | TokenKind::RegExp
            | TokenKind::RParen
            | TokenKind::RBracket
            | TokenKind::RBrace
            | TokenKind::True
            | TokenKind::False
            | TokenKind::Null
            | TokenKind::This
    )
}

/// Whether a `/` at this point of a skipped body opens a regex literal:
/// true unless the previous significant token clearly ends an expression.
pub(super) fn regex_allowed_here(prev_byte: Option<u8>, prev_word: &[u8]) -> bool {
    match prev_byte {
        None => true,
        Some(b) if b.is_ascii_alphanumeric() || b == b'_' || b == b'$' => matches!(
            prev_word,
            b"return"
                | b"typeof"
                | b"instanceof"
                | b"in"
                | b"of"
                | b"new"
                | b"delete"
                | b"void"
                | b"yield"
                | b"await"
                | b"case"
                | b"throw"
                | b"do"
                | b"else"
        ),
        Some(b')' | b']' | b'"' | b'\'' | b'`') => false,
        Some(_) => true,
    }
}

pub(super) fn is_ident_start(b: u8) -> bool {
    b.is_ascii_alphabetic() || b == b'_' || b == b'$' || b >= 0x80
}

pub(super) fn is_ident_continue(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_' || b == b'$' || b >= 0x80
}
