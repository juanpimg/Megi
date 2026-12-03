//! Minimal JSON parser/serializer (ECMA-262 §24.5).

pub(super) enum Json {
    Null,
    Bool(bool),
    Number(f64),
    String(String),
    Array(Vec<Json>),
    Object(Vec<(String, Json)>),
}

pub(super) fn quote_json(text: &str) -> String {
    let mut result = String::with_capacity(text.len() + 2);
    result.push('"');
    for character in text.chars() {
        match character {
            '"' => result.push_str("\\\""),
            '\\' => result.push_str("\\\\"),
            '\n' => result.push_str("\\n"),
            '\r' => result.push_str("\\r"),
            '\t' => result.push_str("\\t"),
            other => result.push(other),
        }
    }
    result.push('"');
    result
}

struct JsonParser<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl<'a> JsonParser<'a> {
    fn peek(&self) -> Option<u8> {
        self.bytes.get(self.at).copied()
    }

    fn skip_ws(&mut self) {
        while self.peek().is_some_and(|byte| byte.is_ascii_whitespace()) {
            self.at += 1;
        }
    }

    fn literal(&mut self, word: &str, value: Json) -> Option<Json> {
        if self.bytes[self.at..].starts_with(word.as_bytes()) {
            self.at += word.len();
            Some(value)
        } else {
            None
        }
    }

    fn parse(&mut self) -> Option<Json> {
        self.skip_ws();
        match self.peek()? {
            b'{' => {
                self.at += 1;
                let mut properties = Vec::new();
                self.skip_ws();
                if self.peek() == Some(b'}') {
                    self.at += 1;
                    return Some(Json::Object(properties));
                }
                loop {
                    self.skip_ws();
                    let key = match self.parse()? {
                        Json::String(key) => key,
                        _ => return None,
                    };
                    self.skip_ws();
                    if self.peek() != Some(b':') {
                        return None;
                    }
                    self.at += 1;
                    let value = self.parse()?;
                    properties.push((key, value));
                    self.skip_ws();
                    match self.peek()? {
                        b',' => self.at += 1,
                        b'}' => {
                            self.at += 1;
                            break;
                        }
                        _ => return None,
                    }
                }
                Some(Json::Object(properties))
            }
            b'[' => {
                self.at += 1;
                let mut values = Vec::new();
                self.skip_ws();
                if self.peek() == Some(b']') {
                    self.at += 1;
                    return Some(Json::Array(values));
                }
                loop {
                    values.push(self.parse()?);
                    self.skip_ws();
                    match self.peek()? {
                        b',' => self.at += 1,
                        b']' => {
                            self.at += 1;
                            break;
                        }
                        _ => return None,
                    }
                }
                Some(Json::Array(values))
            }
            b'"' => {
                self.at += 1;
                let mut text = String::new();
                while let Some(byte) = self.peek() {
                    self.at += 1;
                    match byte {
                        b'"' => return Some(Json::String(text)),
                        b'\\' => {
                            let escaped = self.peek()?;
                            self.at += 1;
                            match escaped {
                                b'n' => text.push('\n'),
                                b'r' => text.push('\r'),
                                b't' => text.push('\t'),
                                b'"' => text.push('"'),
                                b'\\' => text.push('\\'),
                                _ => text.push(escaped as char),
                            }
                        }
                        other => text.push(other as char),
                    }
                }
                None
            }
            b't' => self.literal("true", Json::Bool(true)),
            b'f' => self.literal("false", Json::Bool(false)),
            b'n' => self.literal("null", Json::Null),
            _ => {
                let start = self.at;
                while self.peek().is_some_and(|byte| {
                    byte.is_ascii_digit() || matches!(byte, b'-' | b'+' | b'.' | b'e' | b'E')
                }) {
                    self.at += 1;
                }
                if start == self.at {
                    None
                } else {
                    std::str::from_utf8(&self.bytes[start..self.at])
                        .ok()?
                        .parse::<f64>()
                        .ok()
                        .map(Json::Number)
                }
            }
        }
    }
}

pub(super) fn parse_json(text: &str) -> Option<Json> {
    let mut parser = JsonParser {
        bytes: text.as_bytes(),
        at: 0,
    };
    let value = parser.parse()?;
    parser.skip_ws();
    (parser.at == parser.bytes.len()).then_some(value)
}
