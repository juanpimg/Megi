//! Lexical tokens, source spans, and VM error types for Megi's native JS VM.

use std::fmt;

/// Half-open byte range `[start, end)` within a source string.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Span {
    pub start: u32,
    pub end: u32,
}

impl Span {
    #[must_use]
    pub const fn new(start: u32, end: u32) -> Self {
        Self { start, end }
    }
}

/// Errors produced during lexing, parsing, compilation, or VM execution.
#[derive(Clone, Debug, PartialEq)]
pub enum VmError {
    /// Lexical or syntactic error at byte offset.
    Syntax { message: String, offset: u32 },
    /// Reference to an undefined identifier or uncallable value.
    Reference(String),
    /// Type mismatch during property access or call.
    Type(String),
    /// Uncaught JS exception (`throw`), keeping the value so `catch` and
    /// `assert.throws` can inspect its constructor (ECMA-262 §13.10).
    Thrown(super::value::Value),
    /// Execution step, call-depth, or heap-object budget exceeded.
    BudgetExceeded(&'static str),
}

impl fmt::Display for VmError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Syntax { message, offset } => write!(f, "SyntaxError@{offset}: {message}"),
            Self::Reference(msg) => write!(f, "ReferenceError: {msg}"),
            Self::Type(msg) => write!(f, "TypeError: {msg}"),
            Self::Thrown(value) => write!(f, "Uncaught: {value:?}"),
            Self::BudgetExceeded(kind) => write!(f, "BudgetExceeded: {kind}"),
        }
    }
}

impl std::error::Error for VmError {}

/// Single lexical token produced by [`super::lexer::Lexer`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Token {
    pub kind: TokenKind,
    pub span: Span,
    pub line_before: bool,
}

/// ECMAScript lexical token kinds required by M-JS1/M-JS2.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TokenKind {
    // Keywords
    Var,
    Let,
    Const,
    Function,
    Return,
    If,
    Else,
    While,
    For,
    Do,
    Break,
    Continue,
    Try,
    Catch,
    Finally,
    Throw,
    New,
    This,
    TypeOf,
    Void,
    Delete,
    In,
    InstanceOf,
    True,
    False,
    Null,
    Switch,
    Case,
    Default,
    Class,
    Extends,
    Super,

    // Literals & Identifiers
    Number,
    String,
    /// Regex literal `/pattern/flags` (ECMA-262 §12.8.5).
    RegExp,
    Template,
    Ident,

    // Punctuators & Operators
    LParen,
    RParen,
    LBrace,
    RBrace,
    LBracket,
    RBracket,
    Semi,
    Comma,
    Dot,
    Colon,
    Question,
    Plus,
    Minus,
    Star,
    Slash,
    Percent,
    StarStar,
    PlusPlus,
    MinusMinus,
    Eq,
    EqEq,
    EqEqEq,
    Bang,
    BangEq,
    BangEqEq,
    Lt,
    Le,
    Gt,
    Ge,
    Amp,
    AmpAmp,
    Pipe,
    PipePipe,
    Caret,
    Tilde,
    Shl,
    Shr,
    Ushr,
    PlusEq,
    MinusEq,
    StarEq,
    SlashEq,
    PercentEq,
    PipeEq,
    AmpEq,
    CaretEq,
    Arrow,
    QuestionQuestion,
    Eof,
}

impl TokenKind {
    /// Looks up reserved keywords from an identifier slice.
    #[must_use]
    pub fn keyword(word: &str) -> Option<Self> {
        match word {
            "var" => Some(Self::Var),
            "let" => Some(Self::Let),
            "const" => Some(Self::Const),
            "function" => Some(Self::Function),
            "return" => Some(Self::Return),
            "if" => Some(Self::If),
            "else" => Some(Self::Else),
            "while" => Some(Self::While),
            "for" => Some(Self::For),
            "do" => Some(Self::Do),
            "break" => Some(Self::Break),
            "continue" => Some(Self::Continue),
            "try" => Some(Self::Try),
            "catch" => Some(Self::Catch),
            "finally" => Some(Self::Finally),
            "throw" => Some(Self::Throw),
            "new" => Some(Self::New),
            "this" => Some(Self::This),
            "typeof" => Some(Self::TypeOf),
            "void" => Some(Self::Void),
            "delete" => Some(Self::Delete),
            "in" => Some(Self::In),
            "instanceof" => Some(Self::InstanceOf),
            "true" => Some(Self::True),
            "false" => Some(Self::False),
            "null" => Some(Self::Null),
            "switch" => Some(Self::Switch),
            "case" => Some(Self::Case),
            "default" => Some(Self::Default),
            "class" => Some(Self::Class),
            "extends" => Some(Self::Extends),
            "super" => Some(Self::Super),
            _ => None,
        }
    }
}
