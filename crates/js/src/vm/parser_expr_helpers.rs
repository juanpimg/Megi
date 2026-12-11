//! Literal decoders and infix/assignment target helpers for the Pratt
//! expression parser. Split from `parser_expr` for the per-file size cap.

use super::ast::{AssignOp, AssignTarget, BinOp, Expr, LogicalOp};
use super::token::{TokenKind, VmError};

pub(super) fn expr_to_target(expr: Expr, offset: u32) -> Result<AssignTarget, VmError> {
    match expr {
        Expr::Ident(name) => Ok(AssignTarget::Ident(name)),
        Expr::Member { object, prop } => Ok(AssignTarget::Member { object, prop }),
        Expr::Index { object, index } => Ok(AssignTarget::Index { object, index }),
        _ => Err(VmError::Syntax {
            message: "invalid assignment target".to_owned(),
            offset,
        }),
    }
}

pub(super) fn token_to_assign_op(kind: TokenKind) -> Option<AssignOp> {
    match kind {
        TokenKind::Eq => Some(AssignOp::Assign),
        TokenKind::PlusEq => Some(AssignOp::AddAssign),
        TokenKind::MinusEq => Some(AssignOp::SubAssign),
        TokenKind::StarEq => Some(AssignOp::MulAssign),
        TokenKind::SlashEq => Some(AssignOp::DivAssign),
        TokenKind::PercentEq => Some(AssignOp::ModAssign),
        TokenKind::PipeEq => Some(AssignOp::BitOrAssign),
        TokenKind::AmpEq => Some(AssignOp::BitAndAssign),
        TokenKind::CaretEq => Some(AssignOp::BitXorAssign),
        _ => None,
    }
}

pub(super) fn infix_bp(kind: TokenKind) -> Option<(u8, u8)> {
    Some(match kind {
        TokenKind::PipePipe | TokenKind::QuestionQuestion => (3, 4),
        TokenKind::AmpAmp => (5, 6),
        TokenKind::Pipe => (7, 8),
        TokenKind::Caret => (9, 10),
        TokenKind::Amp => (11, 12),
        TokenKind::EqEq | TokenKind::BangEq | TokenKind::EqEqEq | TokenKind::BangEqEq => (13, 14),
        TokenKind::Lt
        | TokenKind::Le
        | TokenKind::Gt
        | TokenKind::Ge
        | TokenKind::In
        | TokenKind::InstanceOf => (15, 16),
        TokenKind::Shl | TokenKind::Shr | TokenKind::Ushr => (17, 18),
        TokenKind::Plus | TokenKind::Minus => (19, 20),
        TokenKind::Star | TokenKind::Slash | TokenKind::Percent => (21, 22),
        TokenKind::StarStar => (24, 23),
        _ => return None,
    })
}

pub(super) fn build_infix(kind: TokenKind, lhs: Expr, rhs: Expr) -> Expr {
    if let Some(op) = match kind {
        TokenKind::AmpAmp => Some(LogicalOp::And),
        TokenKind::PipePipe => Some(LogicalOp::Or),
        TokenKind::QuestionQuestion => Some(LogicalOp::Nullish),
        _ => None,
    } {
        return Expr::Logical {
            op,
            lhs: Box::new(lhs),
            rhs: Box::new(rhs),
        };
    }
    let op = match kind {
        TokenKind::Plus => BinOp::Add,
        TokenKind::Minus => BinOp::Sub,
        TokenKind::Star => BinOp::Mul,
        TokenKind::Slash => BinOp::Div,
        TokenKind::Percent => BinOp::Mod,
        TokenKind::StarStar => BinOp::Pow,
        TokenKind::Amp => BinOp::BitAnd,
        TokenKind::Pipe => BinOp::BitOr,
        TokenKind::Caret => BinOp::BitXor,
        TokenKind::Shl => BinOp::Shl,
        TokenKind::Shr => BinOp::Shr,
        TokenKind::Ushr => BinOp::Ushr,
        TokenKind::EqEq => BinOp::Eq,
        TokenKind::EqEqEq => BinOp::StrictEq,
        TokenKind::BangEq => BinOp::Ne,
        TokenKind::BangEqEq => BinOp::StrictNe,
        TokenKind::Lt => BinOp::Lt,
        TokenKind::Le => BinOp::Le,
        TokenKind::Gt => BinOp::Gt,
        TokenKind::Ge => BinOp::Ge,
        TokenKind::In => BinOp::In,
        TokenKind::InstanceOf => BinOp::InstanceOf,
        _ => unreachable!("guarded by infix_bp"),
    };
    Expr::Binary {
        op,
        lhs: Box::new(lhs),
        rhs: Box::new(rhs),
    }
}

pub(super) fn unescape_string(raw: &str) -> String {
    let inner = raw.get(1..raw.len().saturating_sub(1)).unwrap_or(raw);
    decode_escapes(inner)
}

/// Decodes ECMA-262 §12.9.3 escape sequences in the *inner* text of a string
/// or template literal chunk (quotes already stripped).
pub(super) fn decode_escapes(inner: &str) -> String {
    let chars: Vec<char> = inner.chars().collect();
    let mut out = String::with_capacity(inner.len());
    let mut i = 0_usize;
    while i < chars.len() {
        let c = chars[i];
        i += 1;
        if c != '\\' {
            out.push(c);
            continue;
        }
        let Some(esc) = chars.get(i).copied() else {
            break;
        };
        i += 1;
        match esc {
            'n' => out.push('\n'),
            'r' => out.push('\r'),
            't' => out.push('\t'),
            // ECMA-262 \u00a712.9.3: \b U+0008, \f U+000C, \v U+000B.
            'b' => out.push('\u{0008}'),
            'f' => out.push('\u{000c}'),
            'v' => out.push('\u{000b}'),
            '0'..='7' => {
                // Annex B legacy octal escape: up to three octal digits
                // when the first is 0..3, two when it is 4..7. A `0`
                // followed by 8/9 stays NUL and leaves the digit literal.
                let mut value = esc.to_digit(8).unwrap_or(0);
                let max_more = if value <= 3 { 2 } else { 1 };
                for _ in 0..max_more {
                    match chars.get(i) {
                        Some(&d @ '0'..='7') => {
                            value = value * 8 + d.to_digit(8).unwrap_or(0);
                            i += 1;
                        }
                        _ => break,
                    }
                }
                out.push(char::from_u32(value).unwrap_or('\u{fffd}'));
            }
            '\\' => out.push('\\'),
            '\'' => out.push('\''),
            '"' => out.push('"'),
            '`' => out.push('`'),
            '$' => out.push('$'),
            '\n' => {}
            '\r' => {
                if chars.get(i) == Some(&'\n') {
                    i += 1;
                }
            }
            'x' => {
                let a = chars.get(i).copied();
                let b = chars.get(i + 1).copied();
                i += usize::from(a.is_some()) + usize::from(b.is_some());
                if let (Some(a), Some(b)) = (a, b)
                    && let Ok(v) = u8::from_str_radix(&format!("{a}{b}"), 16)
                {
                    out.push(v as char);
                }
            }
            // ECMA-262 \u00a711.8.4: `\uHHHH` is one code point, including control
            // characters such as the tab/vertical-tab used by Test262.
            'u' => {
                let mut hex = String::with_capacity(4);
                for _ in 0..4 {
                    if let Some(digit) = chars.get(i).copied() {
                        hex.push(digit);
                        i += 1;
                    }
                }
                if let Ok(value) = u32::from_str_radix(&hex, 16) {
                    if (0xD800..0xDC00).contains(&value) {
                        // High surrogate: combine with a following
                        // \uDC00-\uDFFF escape into one scalar; a lone half
                        // materializes as U+FFFD (Rust strings cannot hold
                        // lone surrogates — the WTF-16 storage gap).
                        let low = (chars.get(i) == Some(&'\\') && chars.get(i + 1) == Some(&'u'))
                            .then(|| {
                                let mut low_hex = String::with_capacity(4);
                                for offset in 0..4 {
                                    low_hex.push(*chars.get(i + 2 + offset)?);
                                }
                                u32::from_str_radix(&low_hex, 16)
                                    .ok()
                                    .filter(|v| (0xDC00..0xE000).contains(v))
                            })
                            .flatten();
                        match low {
                            Some(low) => {
                                i += 6;
                                let scalar = 0x10000 + ((value - 0xD800) << 10) + (low - 0xDC00);
                                out.push(char::from_u32(scalar).unwrap_or('\u{fffd}'));
                            }
                            None => out.push('\u{fffd}'),
                        }
                    } else if let Some(character) = char::from_u32(value) {
                        out.push(character);
                    } else {
                        out.push('\u{fffd}');
                    }
                }
            }
            other => out.push(other),
        }
    }
    out
}

/// Decodes `\uHHHH` / `\u{HHHH...}` escapes in an IdentifierName (§11.1).
pub(super) fn decode_identifier(raw: &str) -> String {
    let bytes = raw.as_bytes();
    let mut out = String::with_capacity(raw.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'\\' && bytes.get(index + 1) == Some(&b'u') {
            let mut cursor = index + 2;
            let digits = if bytes.get(cursor) == Some(&b'{') {
                cursor += 1;
                let begin = cursor;
                while cursor < bytes.len() && bytes[cursor].is_ascii_hexdigit() {
                    cursor += 1;
                }
                let digits = &raw[begin..cursor];
                if bytes.get(cursor) == Some(&b'}') {
                    cursor += 1;
                }
                digits
            } else {
                let begin = cursor;
                cursor = (cursor + 4).min(bytes.len());
                &raw[begin..cursor]
            };
            if let Ok(value) = u32::from_str_radix(digits, 16)
                && let Some(ch) = char::from_u32(value)
            {
                out.push(ch);
            }
            index = cursor;
        } else {
            let ch = raw[index..].chars().next().expect("non-empty identifier");
            out.push(ch);
            index += ch.len_utf8();
        }
    }
    out
}

pub(super) fn parse_number(raw: &str) -> Option<f64> {
    let cleaned: String = raw.chars().filter(|&c| c != '_').collect();
    if let Some(hex) = cleaned
        .strip_prefix("0x")
        .or_else(|| cleaned.strip_prefix("0X"))
    {
        return u128::from_str_radix(hex, 16).ok().map(|v| v as f64);
    }
    if let Some(bin) = cleaned
        .strip_prefix("0b")
        .or_else(|| cleaned.strip_prefix("0B"))
    {
        return u128::from_str_radix(bin, 2).ok().map(|v| v as f64);
    }
    if let Some(oct) = cleaned
        .strip_prefix("0o")
        .or_else(|| cleaned.strip_prefix("0O"))
    {
        return u128::from_str_radix(oct, 8).ok().map(|v| v as f64);
    }
    // Annex B legacy octal (sloppy mode): 0 followed only by octal digits
    // is octal; containing 8/9 it stays a NonOctalDecimal (decimal).
    if cleaned.len() > 1
        && cleaned.starts_with('0')
        && cleaned[1..].chars().all(|c| ('0'..='7').contains(&c))
    {
        return u128::from_str_radix(&cleaned, 8).ok().map(|v| v as f64);
    }
    cleaned.parse::<f64>().ok()
}
