//! Numeric literal scanning for the lexer (decimal/hex/octal/binary).
//! Split from `lexer` for the per-file size cap.

use super::lexer::Lexer;
use super::token::VmError;

impl<'a> Lexer<'a> {
    pub(super) fn scan_number(&mut self) -> Result<(), VmError> {
        if self.src[self.pos] == b'0' {
            match self.src.get(self.pos + 1).copied() {
                Some(b'x' | b'X') => {
                    return self.scan_radix(2, |c| c.is_ascii_hexdigit() || c == b'_');
                }
                Some(b'b' | b'B') => {
                    return self.scan_radix(2, |c| c == b'0' || c == b'1' || c == b'_');
                }
                Some(b'o' | b'O') => {
                    return self.scan_radix(2, |c| (b'0'..=b'7').contains(&c) || c == b'_');
                }
                _ => {}
            }
        }
        let int_start = self.pos;
        self.scan_digits();
        self.check_separators(int_start)?;
        if self.src.get(self.pos) == Some(&b'.') {
            self.pos += 1;
            let frac_start = self.pos;
            self.scan_digits();
            self.check_separators(frac_start)?;
        }
        if matches!(self.src.get(self.pos), Some(b'e' | b'E')) {
            self.pos += 1;
            if matches!(self.src.get(self.pos), Some(b'+' | b'-')) {
                self.pos += 1;
            }
            if !self.peek_is_digit(0) {
                return Err(VmError::Syntax {
                    message: "invalid numeric exponent".to_owned(),
                    offset: self.pos as u32,
                });
            }
            let exp_start = self.pos;
            self.scan_digits();
            self.check_separators(exp_start)?;
        }
        // ECMA-262 §12.9: the `n` suffix makes a decimal literal a BigInt.
        if self.src.get(self.pos) == Some(&b'n') {
            self.pos += 1;
        }
        Ok(())
    }

    pub(super) fn scan_radix(
        &mut self,
        prefix_len: usize,
        pred: impl Fn(u8) -> bool,
    ) -> Result<(), VmError> {
        let start = self.pos as u32;
        self.pos += prefix_len;
        let begin = self.pos;
        while self.src.get(self.pos).copied().is_some_and(&pred) {
            self.pos += 1;
        }
        if self.pos == begin {
            return Err(VmError::Syntax {
                message: "empty radix number literal".to_owned(),
                offset: start,
            });
        }
        self.check_separators(begin)?;
        // BigInt suffix on hexadecimal/binary/octal literals.
        if self.src.get(self.pos) == Some(&b'n') {
            self.pos += 1;
        }
        Ok(())
    }

    /// ECMA-262 §12.9: `_` separators may only sit between digits inside
    /// one digit run (never leading, trailing, or doubled).
    fn check_separators(&self, start: usize) -> Result<(), VmError> {
        let run = &self.src[start..self.pos];
        let invalid = run.first() == Some(&b'_')
            || run.last() == Some(&b'_')
            || run.windows(2).any(|pair| pair == b"__");
        if invalid {
            return Err(VmError::Syntax {
                message: "invalid digit separator in numeric literal".to_owned(),
                offset: start as u32,
            });
        }
        Ok(())
    }

    pub(super) fn scan_digits(&mut self) {
        while let Some(&b) = self.src.get(self.pos) {
            if b.is_ascii_digit() || b == b'_' {
                self.pos += 1;
            } else {
                break;
            }
        }
    }

    /// Consumes a `\uHHHH` or `\u{HHHH...}` sequence at the cursor.
    pub(super) fn skip_unicode_escape(&mut self) -> bool {
        if self.src.get(self.pos) != Some(&b'\\') || self.src.get(self.pos + 1) != Some(&b'u') {
            return false;
        }
        let mut cursor = self.pos + 2;
        if self.src.get(cursor) == Some(&b'{') {
            cursor += 1;
            while cursor < self.src.len() && self.src[cursor].is_ascii_hexdigit() {
                cursor += 1;
            }
            if self.src.get(cursor) != Some(&b'}') {
                return false;
            }
            cursor += 1;
        } else {
            for _ in 0..4 {
                if !self.src.get(cursor).is_some_and(u8::is_ascii_hexdigit) {
                    return false;
                }
                cursor += 1;
            }
        }
        self.pos = cursor;
        true
    }
}
