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

/// Minimal ECMA-262 §22.2 regex matcher for the anchored character-class
/// patterns used by Megi's own preludes. No dependency, no unsafe, no captures.
pub fn regex_test(pattern: &str, flags: &str, input: &str) -> bool {
    #[derive(Clone)]
    enum Atom {
        Any,
        Char(char),
        Class(Vec<(char, char)>, bool),
    }
    let parse_class = |chars: &mut std::iter::Peekable<std::str::Chars<'_>>| -> Vec<(char, char)> {
        let mut ranges = Vec::new();
        while let Some(c) = chars.next() {
            if c == ']' {
                break;
            }
            if chars.peek() == Some(&'-') {
                chars.next();
                if let Some(end) = chars.next() {
                    ranges.push((c, end));
                }
            } else {
                ranges.push((c, c));
            }
        }
        ranges
    };
    let mut atoms: Vec<(Atom, usize, Option<usize>)> = Vec::new();
    let anchored_start = pattern.starts_with('^');
    let anchored_end = pattern.ends_with('$') && !pattern.ends_with("\\$");
    let end = pattern.len() - usize::from(anchored_end);
    let mut chars = pattern[usize::from(anchored_start)..end].chars().peekable();
    while let Some(c) = chars.next() {
        let atom = match c {
            '.' => Atom::Any,
            '\\' => Atom::Char(chars.next().unwrap_or('\\')),
            '[' => {
                let negate = chars.peek() == Some(&'^');
                if negate {
                    chars.next();
                }
                Atom::Class(parse_class(&mut chars), negate)
            }
            other => Atom::Char(other),
        };
        let (min, max) = match chars.peek() {
            Some('*') => {
                chars.next();
                (0, None)
            }
            Some('+') => {
                chars.next();
                (1, None)
            }
            Some('?') => {
                chars.next();
                (0, Some(1))
            }
            _ => (1, Some(1)),
        };
        atoms.push((atom, min, max));
    }
    let haystack: Vec<char> = if flags.contains('i') {
        input.to_lowercase().chars().collect()
    } else {
        input.chars().collect()
    };
    fn matches(
        atoms: &[(Atom, usize, Option<usize>)],
        index: usize,
        input: &[char],
        anchored_end: bool,
    ) -> bool {
        if index == atoms.len() {
            return !anchored_end || input.is_empty();
        }
        let (atom, min, max) = &atoms[index];
        let one = |c: char| match atom {
            Atom::Any => c != '\n',
            Atom::Char(expected) => c == *expected,
            Atom::Class(ranges, negate) => {
                ranges.iter().any(|(a, b)| *a <= c && c <= *b) != *negate
            }
        };
        let mut count = 0;
        while count < input.len() && one(input[count]) && max.is_none_or(|m| count < m) {
            count += 1;
        }
        if count < *min {
            return false;
        }
        for take in (*min..=count).rev() {
            if matches(atoms, index + 1, &input[take..], anchored_end) {
                return true;
            }
        }
        false
    }
    if anchored_start {
        return matches(&atoms, 0, &haystack, anchored_end);
    }
    (0..=haystack.len()).any(|start| matches(&atoms, 0, &haystack[start..], anchored_end))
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
