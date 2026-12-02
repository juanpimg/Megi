//! Comment states (§13.2.5.43–§13.2.5.52).

use super::*;

impl Tokenizer {
    pub(super) fn step_comment_states(&mut self) -> bool {
        match self.state {
            TokenizerState::CommentStart => match self.consume_next() {
                Some(0x2D) => {
                    self.state = TokenizerState::CommentStartDash;
                }
                Some(0x3E) => {
                    self.record_error(ParseErrorCode::AbruptClosingOfEmptyComment);
                    self.state = TokenizerState::Data;
                    self.emit_current_comment();
                }
                _ => {
                    self.reconsume = true;
                    self.state = TokenizerState::Comment;
                }
            },

            TokenizerState::CommentStartDash => match self.consume_next() {
                Some(0x2D) => {
                    self.state = TokenizerState::CommentEnd;
                }
                Some(0x3E) => {
                    self.record_error(ParseErrorCode::AbruptClosingOfEmptyComment);
                    self.state = TokenizerState::Data;
                    self.emit_current_comment();
                }
                None => {
                    self.record_error(ParseErrorCode::EofInComment);
                    self.emit_current_comment();
                    self.tokens.push(Token::Eof);
                }
                Some(_) => {
                    self.pending_comment.push('-');
                    self.reconsume = true;
                    self.state = TokenizerState::Comment;
                }
            },

            TokenizerState::Comment => match self.consume_next() {
                Some(0x3C) => {
                    self.pending_comment.push('<');
                    self.state = TokenizerState::CommentLessThanSign;
                }
                Some(0x2D) => {
                    self.state = TokenizerState::CommentEndDash;
                }
                Some(0x00) => {
                    self.record_error(ParseErrorCode::UnexpectedNullCharacter);
                    self.pending_comment.push('\u{FFFD}');
                }
                None => {
                    self.record_error(ParseErrorCode::EofInComment);
                    self.emit_current_comment();
                    self.tokens.push(Token::Eof);
                }
                Some(cp) => {
                    Self::push_cp_to_string(&mut self.pending_comment, cp);
                }
            },

            TokenizerState::CommentLessThanSign => match self.consume_next() {
                Some(0x21) => {
                    self.pending_comment.push('!');
                    self.state = TokenizerState::CommentLessThanSignBang;
                }
                Some(0x3C) => {
                    self.pending_comment.push('<');
                }
                _ => {
                    self.reconsume = true;
                    self.state = TokenizerState::Comment;
                }
            },

            TokenizerState::CommentLessThanSignBang => match self.consume_next() {
                Some(0x2D) => {
                    self.state = TokenizerState::CommentLessThanSignBangDash;
                }
                _ => {
                    self.reconsume = true;
                    self.state = TokenizerState::Comment;
                }
            },

            TokenizerState::CommentLessThanSignBangDash => match self.consume_next() {
                Some(0x2D) => {
                    self.state = TokenizerState::CommentLessThanSignBangDashDash;
                }
                _ => {
                    self.reconsume = true;
                    self.state = TokenizerState::CommentEndDash;
                }
            },

            TokenizerState::CommentLessThanSignBangDashDash => match self.consume_next() {
                Some(0x3E) | None => {
                    self.reconsume = true;
                    self.state = TokenizerState::CommentEnd;
                }
                Some(_) => {
                    self.record_error(ParseErrorCode::NestedComment);
                    self.reconsume = true;
                    self.state = TokenizerState::CommentEnd;
                }
            },

            TokenizerState::CommentEndDash => match self.consume_next() {
                Some(0x2D) => {
                    self.state = TokenizerState::CommentEnd;
                }
                None => {
                    self.record_error(ParseErrorCode::EofInComment);
                    self.emit_current_comment();
                    self.tokens.push(Token::Eof);
                }
                Some(_) => {
                    self.pending_comment.push('-');
                    self.reconsume = true;
                    self.state = TokenizerState::Comment;
                }
            },

            TokenizerState::CommentEnd => match self.consume_next() {
                Some(0x3E) => {
                    self.state = TokenizerState::Data;
                    self.emit_current_comment();
                }
                Some(0x21) => {
                    self.state = TokenizerState::CommentEndBang;
                }
                Some(0x2D) => {
                    self.pending_comment.push('-');
                }
                None => {
                    self.record_error(ParseErrorCode::EofInComment);
                    self.emit_current_comment();
                    self.tokens.push(Token::Eof);
                }
                Some(_) => {
                    self.pending_comment.push_str("--");
                    self.reconsume = true;
                    self.state = TokenizerState::Comment;
                }
            },

            TokenizerState::CommentEndBang => match self.consume_next() {
                Some(0x2D) => {
                    self.pending_comment.push_str("--!");
                    self.state = TokenizerState::CommentEndDash;
                }
                Some(0x3E) => {
                    self.record_error(ParseErrorCode::IncorrectlyClosedComment);
                    self.state = TokenizerState::Data;
                    self.emit_current_comment();
                }
                None => {
                    self.record_error(ParseErrorCode::EofInComment);
                    self.emit_current_comment();
                    self.tokens.push(Token::Eof);
                }
                Some(_) => {
                    self.pending_comment.push_str("--!");
                    self.reconsume = true;
                    self.state = TokenizerState::Comment;
                }
            },
            _ => return false,
        }
        true
    }
}
