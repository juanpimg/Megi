//! Owned ECMAScript values (ECMA-262 §6.1).

use crate::parser::Stmt;

#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    Undefined,
    Null,
    Bool(bool),
    Number(f64),
    String(String),
    /// Handle into `Interpreter::objects`.
    Object(u32),
    /// Closure: handle into `Interpreter::functions` plus its lexical environment.
    Function(u32, u32),
    Native(u32),
    /// `Function.prototype.bind`: captured target, receiver and leading arguments.
    Bound(Box<Value>, Box<Value>, Vec<Value>),
    /// Handle into `Interpreter::promises`.
    Promise(u32),
    /// Regular literal with source and flags; `.test` is implemented by the host.
    Regex(String, String),
    /// Well-known/registered symbol (ECMA-262 §6.1.5). The handle indexes a
    /// descriptor table in `Interpreter`; handle 0 is `Symbol.iterator`.
    Symbol(u32),
}

impl Value {
    pub fn type_of(&self) -> &'static str {
        match self {
            Self::Undefined => "undefined",
            Self::Null => "object",
            Self::Bool(_) => "boolean",
            Self::Number(_) => "number",
            Self::String(_) => "string",
            Self::Object(_) | Self::Promise(_) | Self::Regex(_, _) => "object",
            // Native constructors and host methods are callable JS functions.
            Self::Native(_) => "function",
            Self::Symbol(_) => "symbol",
            Self::Function(_, _) | Self::Bound(_, _, _) => "function",
        }
    }

    pub fn is_truthy(&self) -> bool {
        match self {
            Self::Undefined | Self::Null => false,
            Self::Bool(value) => *value,
            Self::Number(value) => *value != 0.0 && !value.is_nan(),
            Self::String(value) => !value.is_empty(),
            _ => true,
        }
    }

    pub fn to_number(&self) -> f64 {
        match self {
            Self::Undefined => f64::NAN,
            Self::Null => 0.0,
            Self::Bool(value) => {
                if *value {
                    1.0
                } else {
                    0.0
                }
            }
            Self::Number(value) => *value,
            Self::String(value) => parse_number(value),
            _ => f64::NAN,
        }
    }

    pub fn to_js_string(&self) -> String {
        match self {
            Self::Undefined => "undefined".into(),
            Self::Null => "null".into(),
            Self::Bool(value) => value.to_string(),
            Self::Number(value) => format_number(*value),
            Self::String(value) => value.clone(),
            Self::Object(_) | Self::Promise(_) => "[object Object]".into(),
            Self::Function(_, _) | Self::Bound(_, _, _) | Self::Native(_) => {
                "function () { [native code] }".into()
            }
            Self::Regex(source, flags) => format!("/{source}/{flags}"),
            Self::Symbol(_) => "Symbol(Symbol.iterator)".into(),
        }
    }
}

/// ECMA-262 §22.2 regexp test for the patterns Megi's preludes use.
///
/// Delegates to the backtracking matcher in [`crate::regexp`] (classes,
/// escapes, alternation, quantifiers, anchors, `i` flag); the older inline
/// subset that lived here was removed in its favour.
pub fn regex_test(pattern: &str, flags: &str, input: &str) -> bool {
    crate::regexp::test(pattern, flags, input)
}

/// ECMA-262 §22.2.7.2: first match as `(start, end)` char offsets.
pub fn regex_find(pattern: &str, flags: &str, input: &str) -> Option<(usize, usize)> {
    crate::regexp::exec(pattern, flags, input, 0)?
        .groups
        .first()
        .copied()
        .flatten()
}

/// ECMA-262 §22.2.5.11: replaces `RegExp` matches, honouring `$$` and `$&`.
pub fn regex_replace(pattern: &str, flags: &str, input: &str, replacement: &str) -> String {
    let global = flags.contains('g');
    let chars: Vec<char> = input.chars().collect();
    let mut output = String::new();
    let mut cursor = 0;
    while cursor <= chars.len() {
        let rest: String = chars[cursor..].iter().collect();
        let Some((start, end)) = regex_find(pattern, flags, &rest) else {
            break;
        };
        let (start, end) = (cursor + start, cursor + end);
        output.extend(chars[cursor..start].iter());
        let matched: String = chars[start..end].iter().collect();
        output.push_str(&expand_replacement(replacement, &matched));
        if end == start {
            if end < chars.len() {
                output.push(chars[end]);
            }
            cursor = end + 1;
        } else {
            cursor = end;
        }
        if !global {
            break;
        }
    }
    if cursor <= chars.len() {
        output.extend(chars[cursor..].iter());
    }
    output
}

/// ECMA-262 §22.2.5.11: `$$` and `$&` in a replacement string.
fn expand_replacement(replacement: &str, matched: &str) -> String {
    let mut output = String::new();
    let mut chars = replacement.chars();
    while let Some(character) = chars.next() {
        if character != '$' {
            output.push(character);
            continue;
        }
        match chars.next() {
            Some('$') => output.push('$'),
            Some('&') => output.push_str(matched),
            Some(other) => {
                output.push('$');
                output.push(other);
            }
            None => output.push('$'),
        }
    }
    output
}

/// ECMA-262 §7.1.3.1: `Number(string)`, including whitespace and hex literals.
pub fn parse_number(text: &str) -> f64 {
    let text = text.trim();
    if text.is_empty() {
        return 0.0;
    }
    if let Some(hex) = text.strip_prefix("0x").or_else(|| text.strip_prefix("0X")) {
        return u64::from_str_radix(hex, 16)
            .map(|v| v as f64)
            .unwrap_or(f64::NAN);
    }
    match text {
        "Infinity" | "+Infinity" => f64::INFINITY,
        "-Infinity" => f64::NEG_INFINITY,
        "NaN" => f64::NAN,
        _ => text.parse::<f64>().unwrap_or(f64::NAN),
    }
}

/// ECMA-262 §7.1.12.1: shortest decimal that round-trips the number.
pub fn format_number(value: f64) -> String {
    if value.is_nan() {
        return "NaN".into();
    }
    if value == f64::INFINITY {
        return "Infinity".into();
    }
    if value == f64::NEG_INFINITY {
        return "-Infinity".into();
    }
    if value == 0.0 {
        return "0".into();
    }
    if value.fract() == 0.0 && value.abs() < 1e21 {
        return format!("{value:.0}");
    }
    value.to_string()
}

#[derive(Clone, Debug)]
pub struct FunctionSlot {
    #[allow(dead_code)]
    pub name: Option<String>,
    pub params: Vec<String>,
    pub body: Vec<Stmt>,
    #[allow(dead_code)]
    pub env: u32,
    pub is_async: bool,
    pub properties: std::collections::HashMap<String, Value>,
}

#[derive(Clone, Debug, Default)]
pub struct ObjectSlot {
    pub properties: Vec<(String, Value)>,
    pub array: Option<Vec<Value>>,
    pub prototype: Option<u32>,
    /// Host setter callback ids, used by embedded DOM bindings (`innerHTML`, …).
    pub setters: std::collections::HashMap<String, u32>,
    pub getters: std::collections::HashMap<String, u32>,
}

impl ObjectSlot {
    pub fn get(&self, key: &str) -> Option<Value> {
        if let Some((index, array)) = key.parse::<usize>().ok().zip(self.array.as_ref()) {
            return array.get(index).cloned();
        }
        if key == "length"
            && let Some(array) = &self.array
        {
            return Some(Value::Number(array.len() as f64));
        }
        self.properties
            .iter()
            .rev()
            .find(|(name, _)| name == key)
            .map(|(_, value)| value.clone())
    }

    pub fn set(&mut self, key: String, value: Value) {
        if let Ok(index) = key.parse::<usize>()
            && let Some(array) = &mut self.array
        {
            if index >= array.len() {
                array.resize(index + 1, Value::Undefined);
            }
            array[index] = value;
            return;
        }
        if let Some((_, previous)) = self.properties.iter_mut().find(|(name, _)| *name == key) {
            *previous = value;
        } else {
            self.properties.push((key, value));
        }
    }
}
