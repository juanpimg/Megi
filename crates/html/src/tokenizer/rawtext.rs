//! RCDATA/RAWTEXT/script-data end-tag and script escape states (§13.2.5.9–31).

use super::*;
use crate::input_stream::is_ascii_whitespace;

impl Tokenizer {
    pub(super) fn step_rawtext_states(&mut self) -> bool {
        match self.state {
            TokenizerState::RcdataLessThanSign => match self.consume_next() {
                Some(0x2F) => {
                    self.temp_buffer.clear();
                    self.state = TokenizerState::RcdataEndTagOpen;
                }
                _ => {
                    self.emit_char(0x3C);
                    self.reconsume = true;
                    self.state = TokenizerState::Rcdata;
                }
            },

            TokenizerState::RcdataEndTagOpen => match self.consume_next() {
                Some(cp) if (cp as u8).is_ascii_alphabetic() && cp <= 0x7F => {
                    self.pending_tag = Some(PendingTag::new_end());
                    self.reconsume = true;
                    self.state = TokenizerState::RcdataEndTagName;
                }
                _ => {
                    self.emit_char(0x3C);
                    self.emit_char(0x2F);
                    self.reconsume = true;
                    self.state = TokenizerState::Rcdata;
                }
            },

            TokenizerState::RcdataEndTagName => match self.consume_next() {
                Some(cp) if is_ascii_whitespace(cp) && self.is_appropriate_end_tag() => {
                    self.state = TokenizerState::BeforeAttributeName;
                }
                Some(0x2F) if self.is_appropriate_end_tag() => {
                    self.state = TokenizerState::SelfClosingStartTag;
                }
                Some(0x3E) if self.is_appropriate_end_tag() => {
                    self.state = TokenizerState::Data;
                    self.emit_current_tag();
                }
                Some(cp) if (cp as u8).is_ascii_alphabetic() && cp <= 0x7F => {
                    let lower = (cp as u8).to_ascii_lowercase() as char;
                    if let Some(ref mut tag) = self.pending_tag {
                        tag.name.push(lower);
                    }
                    self.push_temp(cp);
                }
                _ => self.flush_temp_buffer_as_end_tag_fallback(TokenizerState::Rcdata),
            },

            TokenizerState::RawtextLessThanSign => match self.consume_next() {
                Some(0x2F) => {
                    self.temp_buffer.clear();
                    self.state = TokenizerState::RawtextEndTagOpen;
                }
                _ => {
                    self.emit_char(0x3C);
                    self.reconsume = true;
                    self.state = TokenizerState::Rawtext;
                }
            },

            TokenizerState::RawtextEndTagOpen => match self.consume_next() {
                Some(cp) if (cp as u8).is_ascii_alphabetic() && cp <= 0x7F => {
                    self.pending_tag = Some(PendingTag::new_end());
                    self.reconsume = true;
                    self.state = TokenizerState::RawtextEndTagName;
                }
                _ => {
                    self.emit_char(0x3C);
                    self.emit_char(0x2F);
                    self.reconsume = true;
                    self.state = TokenizerState::Rawtext;
                }
            },

            TokenizerState::RawtextEndTagName => match self.consume_next() {
                Some(cp) if is_ascii_whitespace(cp) && self.is_appropriate_end_tag() => {
                    self.state = TokenizerState::BeforeAttributeName;
                }
                Some(0x2F) if self.is_appropriate_end_tag() => {
                    self.state = TokenizerState::SelfClosingStartTag;
                }
                Some(0x3E) if self.is_appropriate_end_tag() => {
                    self.state = TokenizerState::Data;
                    self.emit_current_tag();
                }
                Some(cp) if (cp as u8).is_ascii_alphabetic() && cp <= 0x7F => {
                    let lower = (cp as u8).to_ascii_lowercase() as char;
                    if let Some(ref mut tag) = self.pending_tag {
                        tag.name.push(lower);
                    }
                    self.push_temp(cp);
                }
                _ => self.flush_temp_buffer_as_end_tag_fallback(TokenizerState::Rawtext),
            },

            TokenizerState::ScriptDataLessThanSign => match self.consume_next() {
                Some(0x2F) => {
                    self.temp_buffer.clear();
                    self.state = TokenizerState::ScriptDataEndTagOpen;
                }
                Some(0x21) => {
                    self.emit_char(0x3C);
                    self.emit_char(0x21);
                    self.state = TokenizerState::ScriptDataEscapeStart;
                }
                _ => {
                    self.emit_char(0x3C);
                    self.reconsume = true;
                    self.state = TokenizerState::ScriptData;
                }
            },

            TokenizerState::ScriptDataEndTagOpen => match self.consume_next() {
                Some(cp) if (cp as u8).is_ascii_alphabetic() && cp <= 0x7F => {
                    self.pending_tag = Some(PendingTag::new_end());
                    self.reconsume = true;
                    self.state = TokenizerState::ScriptDataEndTagName;
                }
                _ => {
                    self.emit_char(0x3C);
                    self.emit_char(0x2F);
                    self.reconsume = true;
                    self.state = TokenizerState::ScriptData;
                }
            },

            TokenizerState::ScriptDataEndTagName => match self.consume_next() {
                Some(cp) if is_ascii_whitespace(cp) && self.is_appropriate_end_tag() => {
                    self.state = TokenizerState::BeforeAttributeName;
                }
                Some(0x2F) if self.is_appropriate_end_tag() => {
                    self.state = TokenizerState::SelfClosingStartTag;
                }
                Some(0x3E) if self.is_appropriate_end_tag() => {
                    self.state = TokenizerState::Data;
                    self.emit_current_tag();
                }
                Some(cp) if (cp as u8).is_ascii_alphabetic() && cp <= 0x7F => {
                    let lower = (cp as u8).to_ascii_lowercase() as char;
                    if let Some(ref mut tag) = self.pending_tag {
                        tag.name.push(lower);
                    }
                    self.push_temp(cp);
                }
                _ => self.flush_temp_buffer_as_end_tag_fallback(TokenizerState::ScriptData),
            },

            TokenizerState::ScriptDataEscapeStart => match self.consume_next() {
                Some(0x2D) => {
                    self.emit_char(0x2D);
                    self.state = TokenizerState::ScriptDataEscapeStartDash;
                }
                _ => {
                    self.reconsume = true;
                    self.state = TokenizerState::ScriptData;
                }
            },

            TokenizerState::ScriptDataEscapeStartDash => match self.consume_next() {
                Some(0x2D) => {
                    self.emit_char(0x2D);
                    self.state = TokenizerState::ScriptDataEscapedDashDash;
                }
                _ => {
                    self.reconsume = true;
                    self.state = TokenizerState::ScriptData;
                }
            },

            TokenizerState::ScriptDataEscaped => match self.consume_next() {
                Some(0x2D) => {
                    self.emit_char(0x2D);
                    self.state = TokenizerState::ScriptDataEscapedDash;
                }
                Some(0x3C) => {
                    self.state = TokenizerState::ScriptDataEscapedLessThanSign;
                }
                Some(0x00) => {
                    self.record_error(ParseErrorCode::UnexpectedNullCharacter);
                    self.emit_char(0xFFFD);
                }
                None => {
                    self.record_error(ParseErrorCode::EofInScriptHtmlCommentLikeText);
                    self.tokens.push(Token::Eof);
                }
                Some(cp) => self.emit_char(cp),
            },

            TokenizerState::ScriptDataEscapedDash => match self.consume_next() {
                Some(0x2D) => {
                    self.emit_char(0x2D);
                    self.state = TokenizerState::ScriptDataEscapedDashDash;
                }
                Some(0x3C) => {
                    self.state = TokenizerState::ScriptDataEscapedLessThanSign;
                }
                Some(0x00) => {
                    self.record_error(ParseErrorCode::UnexpectedNullCharacter);
                    self.emit_char(0xFFFD);
                    self.state = TokenizerState::ScriptDataEscaped;
                }
                None => {
                    self.record_error(ParseErrorCode::EofInScriptHtmlCommentLikeText);
                    self.tokens.push(Token::Eof);
                }
                Some(cp) => {
                    self.emit_char(cp);
                    self.state = TokenizerState::ScriptDataEscaped;
                }
            },

            TokenizerState::ScriptDataEscapedDashDash => match self.consume_next() {
                Some(0x2D) => {
                    self.emit_char(0x2D);
                }
                Some(0x3C) => {
                    self.state = TokenizerState::ScriptDataEscapedLessThanSign;
                }
                Some(0x3E) => {
                    self.emit_char(0x3E);
                    self.state = TokenizerState::ScriptData;
                }
                Some(0x00) => {
                    self.record_error(ParseErrorCode::UnexpectedNullCharacter);
                    self.emit_char(0xFFFD);
                    self.state = TokenizerState::ScriptDataEscaped;
                }
                None => {
                    self.record_error(ParseErrorCode::EofInScriptHtmlCommentLikeText);
                    self.tokens.push(Token::Eof);
                }
                Some(cp) => {
                    self.emit_char(cp);
                    self.state = TokenizerState::ScriptDataEscaped;
                }
            },

            TokenizerState::ScriptDataEscapedLessThanSign => match self.consume_next() {
                Some(0x2F) => {
                    self.temp_buffer.clear();
                    self.state = TokenizerState::ScriptDataEscapedEndTagOpen;
                }
                Some(cp) if (cp as u8).is_ascii_alphabetic() && cp <= 0x7F => {
                    self.temp_buffer.clear();
                    self.emit_char(0x3C);
                    self.reconsume = true;
                    self.state = TokenizerState::ScriptDataDoubleEscapeStart;
                }
                _ => {
                    self.emit_char(0x3C);
                    self.reconsume = true;
                    self.state = TokenizerState::ScriptDataEscaped;
                }
            },

            TokenizerState::ScriptDataEscapedEndTagOpen => match self.consume_next() {
                Some(cp) if (cp as u8).is_ascii_alphabetic() && cp <= 0x7F => {
                    self.pending_tag = Some(PendingTag::new_end());
                    self.reconsume = true;
                    self.state = TokenizerState::ScriptDataEscapedEndTagName;
                }
                _ => {
                    self.emit_char(0x3C);
                    self.emit_char(0x2F);
                    self.reconsume = true;
                    self.state = TokenizerState::ScriptDataEscaped;
                }
            },

            TokenizerState::ScriptDataEscapedEndTagName => match self.consume_next() {
                Some(cp) if is_ascii_whitespace(cp) && self.is_appropriate_end_tag() => {
                    self.state = TokenizerState::BeforeAttributeName;
                }
                Some(0x2F) if self.is_appropriate_end_tag() => {
                    self.state = TokenizerState::SelfClosingStartTag;
                }
                Some(0x3E) if self.is_appropriate_end_tag() => {
                    self.state = TokenizerState::Data;
                    self.emit_current_tag();
                }
                Some(cp) if (cp as u8).is_ascii_alphabetic() && cp <= 0x7F => {
                    let lower = (cp as u8).to_ascii_lowercase() as char;
                    if let Some(ref mut tag) = self.pending_tag {
                        tag.name.push(lower);
                    }
                    self.push_temp(cp);
                }
                _ => self.flush_temp_buffer_as_end_tag_fallback(TokenizerState::ScriptDataEscaped),
            },

            TokenizerState::ScriptDataDoubleEscapeStart => match self.consume_next() {
                Some(cp) if is_ascii_whitespace(cp) || matches!(cp, 0x2F | 0x3E) => {
                    let is_script = self.temp_buffer
                        == [
                            b's' as u32,
                            b'c' as u32,
                            b'r' as u32,
                            b'i' as u32,
                            b'p' as u32,
                            b't' as u32,
                        ];
                    self.emit_char(cp);
                    self.state = if is_script {
                        TokenizerState::ScriptDataDoubleEscaped
                    } else {
                        TokenizerState::ScriptDataEscaped
                    };
                }
                Some(cp) if (cp as u8).is_ascii_alphabetic() && cp <= 0x7F => {
                    self.push_temp((cp as u8).to_ascii_lowercase() as u32);
                    self.emit_char(cp);
                }
                _ => {
                    self.reconsume = true;
                    self.state = TokenizerState::ScriptDataEscaped;
                }
            },

            TokenizerState::ScriptDataDoubleEscaped => match self.consume_next() {
                Some(0x2D) => {
                    self.emit_char(0x2D);
                    self.state = TokenizerState::ScriptDataDoubleEscapedDash;
                }
                Some(0x3C) => {
                    self.emit_char(0x3C);
                    self.state = TokenizerState::ScriptDataDoubleEscapedLessThanSign;
                }
                Some(0x00) => {
                    self.record_error(ParseErrorCode::UnexpectedNullCharacter);
                    self.emit_char(0xFFFD);
                }
                None => {
                    self.record_error(ParseErrorCode::EofInScriptHtmlCommentLikeText);
                    self.tokens.push(Token::Eof);
                }
                Some(cp) => self.emit_char(cp),
            },

            TokenizerState::ScriptDataDoubleEscapedDash => match self.consume_next() {
                Some(0x2D) => {
                    self.emit_char(0x2D);
                    self.state = TokenizerState::ScriptDataDoubleEscapedDashDash;
                }
                Some(0x3C) => {
                    self.emit_char(0x3C);
                    self.state = TokenizerState::ScriptDataDoubleEscapedLessThanSign;
                }
                Some(0x00) => {
                    self.record_error(ParseErrorCode::UnexpectedNullCharacter);
                    self.emit_char(0xFFFD);
                    self.state = TokenizerState::ScriptDataDoubleEscaped;
                }
                None => {
                    self.record_error(ParseErrorCode::EofInScriptHtmlCommentLikeText);
                    self.tokens.push(Token::Eof);
                }
                Some(cp) => {
                    self.emit_char(cp);
                    self.state = TokenizerState::ScriptDataDoubleEscaped;
                }
            },

            TokenizerState::ScriptDataDoubleEscapedDashDash => match self.consume_next() {
                Some(0x2D) => {
                    self.emit_char(0x2D);
                }
                Some(0x3C) => {
                    self.emit_char(0x3C);
                    self.state = TokenizerState::ScriptDataDoubleEscapedLessThanSign;
                }
                Some(0x3E) => {
                    self.emit_char(0x3E);
                    self.state = TokenizerState::ScriptData;
                }
                Some(0x00) => {
                    self.record_error(ParseErrorCode::UnexpectedNullCharacter);
                    self.emit_char(0xFFFD);
                    self.state = TokenizerState::ScriptDataDoubleEscaped;
                }
                None => {
                    self.record_error(ParseErrorCode::EofInScriptHtmlCommentLikeText);
                    self.tokens.push(Token::Eof);
                }
                Some(cp) => {
                    self.emit_char(cp);
                    self.state = TokenizerState::ScriptDataDoubleEscaped;
                }
            },

            TokenizerState::ScriptDataDoubleEscapedLessThanSign => match self.consume_next() {
                Some(0x2F) => {
                    self.temp_buffer.clear();
                    self.emit_char(0x2F);
                    self.state = TokenizerState::ScriptDataDoubleEscapeEnd;
                }
                _ => {
                    self.reconsume = true;
                    self.state = TokenizerState::ScriptDataDoubleEscaped;
                }
            },

            TokenizerState::ScriptDataDoubleEscapeEnd => match self.consume_next() {
                Some(cp) if is_ascii_whitespace(cp) || matches!(cp, 0x2F | 0x3E) => {
                    let is_script = self.temp_buffer
                        == [
                            b's' as u32,
                            b'c' as u32,
                            b'r' as u32,
                            b'i' as u32,
                            b'p' as u32,
                            b't' as u32,
                        ];
                    self.emit_char(cp);
                    self.state = if is_script {
                        TokenizerState::ScriptDataEscaped
                    } else {
                        TokenizerState::ScriptDataDoubleEscaped
                    };
                }
                Some(cp) if (cp as u8).is_ascii_alphabetic() && cp <= 0x7F => {
                    self.push_temp((cp as u8).to_ascii_lowercase() as u32);
                    self.emit_char(cp);
                }
                _ => {
                    self.reconsume = true;
                    self.state = TokenizerState::ScriptDataDoubleEscaped;
                }
            },
            _ => return false,
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::super::Tokenizer;
    use super::super::types::TokenizerConfig;

    #[test]
    fn script_double_escape_temp_buffer_respects_cap() {
        let html = format!(
            "<script><!--<script{}",
            "a".repeat(super::super::MAX_TOKEN_BYTES + 1024)
        );
        let mut tok = Tokenizer::from_str_input(&html, TokenizerConfig::default());
        let mut max_len = 0;
        while !matches!(tok.tokens.last(), Some(super::super::Token::Eof)) {
            tok.step();
            max_len = max_len.max(tok.temp_buffer.len());
        }
        assert!(
            max_len <= super::super::MAX_TOKEN_BYTES,
            "max_len={max_len}"
        );
    }
}
