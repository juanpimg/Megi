//! Compact AST nodes supporting lazy vs eager function bodies.

use super::token::Span;

/// Top-level parsed JavaScript program.
#[derive(Debug, Clone)]
pub struct Program {
    pub stmts: Vec<Stmt>,
}

/// Function body representation: deferred byte span for lazy parsing, or eager statements.
#[derive(Debug, Clone)]
pub enum FunctionBody {
    Lazy(Span),
    Eager(Vec<Stmt>),
}

/// Parsed function declaration or expression (classic or arrow).
#[derive(Debug, Clone)]
pub struct FunctionAst {
    pub name: Option<String>,
    pub params: Vec<String>,
    pub body: FunctionBody,
    /// `async function` / `async () =>` (ES2017 §14.6): the body may `await`.
    pub is_async: bool,
    /// Arrow functions bind `this` lexically (ECMA-262 §15.3).
    pub is_arrow: bool,
    /// Named function expressions bind their own name in a scope outside
    /// their parameters (ECMA-262 §15.2.5). Declarations and methods do not.
    pub is_named_expression: bool,
}

/// Single `case <expr>:` or `default:` arm inside a `switch` statement.
#[derive(Debug, Clone)]
pub struct SwitchCase {
    pub test: Option<Expr>,
    pub body: Vec<Stmt>,
}

/// Single method or static method inside a `class` body.
#[derive(Debug, Clone)]
pub struct ClassMethod {
    pub name: String,
    pub func: FunctionAst,
    pub is_static: bool,
    pub kind: ClassMethodKind,
}

/// Whether a class member is a plain method or an accessor.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClassMethodKind {
    Method,
    Getter,
    Setter,
}

/// JavaScript statement AST node.
#[derive(Debug, Clone)]
pub enum Stmt {
    VarDecl {
        name: String,
        init: Option<Expr>,
        /// `let`/`const` declarations are block-scoped; `var` is function/global.
        is_lexical: bool,
    },
    FuncDecl(FunctionAst),
    ClassDecl {
        name: String,
        super_class: Option<Expr>,
        ctor: Option<FunctionAst>,
        methods: Vec<ClassMethod>,
    },
    Block(Vec<Stmt>),
    /// A synthetic sequence of declarations without a lexical boundary
    /// (multiple declarators in one statement, destructuring prologues).
    DeclList(Vec<Stmt>),
    If {
        cond: Expr,
        then_branch: Box<Stmt>,
        else_branch: Option<Box<Stmt>>,
    },
    While {
        cond: Expr,
        body: Box<Stmt>,
    },
    DoWhile {
        body: Box<Stmt>,
        cond: Expr,
    },
    Switch {
        disc: Expr,
        cases: Vec<SwitchCase>,
    },
    For {
        init: Option<Box<Stmt>>,
        cond: Option<Expr>,
        update: Option<Expr>,
        body: Box<Stmt>,
    },
    ForIn {
        var_name: String,
        is_decl: bool,
        is_lexical: bool,
        object: Expr,
        body: Box<Stmt>,
    },
    ForOf {
        var_name: String,
        is_decl: bool,
        is_lexical: bool,
        iterable: Expr,
        body: Box<Stmt>,
        is_await: bool,
    },
    Return(Option<Expr>),
    Break(Option<String>),
    Continue(Option<String>),
    Labeled {
        label: String,
        body: Box<Stmt>,
    },
    Throw(Expr),
    Try {
        body: Vec<Stmt>,
        catch_param: Option<String>,
        catch_body: Option<Vec<Stmt>>,
        finally_body: Option<Vec<Stmt>>,
    },
    Expr(Expr),
    Empty,
}

/// Unary prefix operators.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UnaryOp {
    Neg,
    Pos,
    Not,
    BitNot,
    TypeOf,
    Void,
    Delete,
}

/// Binary non-short-circuiting operators.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BinOp {
    Add,
    Sub,
    Mul,
    Div,
    Mod,
    Pow,
    BitAnd,
    BitOr,
    BitXor,
    Shl,
    Shr,
    Ushr,
    Eq,
    StrictEq,
    Ne,
    StrictNe,
    Lt,
    Le,
    Gt,
    Ge,
    In,
    InstanceOf,
}

/// Short-circuiting logical operators.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LogicalOp {
    And,
    Or,
    Nullish,
}

/// Compound assignment operators.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AssignOp {
    Assign,
    AddAssign,
    SubAssign,
    MulAssign,
    DivAssign,
    ModAssign,
    BitOrAssign,
    BitAndAssign,
    BitXorAssign,
    ShlAssign,
    ShrAssign,
    UshrAssign,
    PowAssign,
    AndAssign,
    OrAssign,
    NullishAssign,
}

/// Assignable l-value targets.
#[derive(Debug, Clone)]
pub enum AssignTarget {
    Ident(String),
    Member { object: Box<Expr>, prop: String },
    Index { object: Box<Expr>, index: Box<Expr> },
}

/// JavaScript expression AST node.
#[derive(Debug, Clone)]
pub enum Expr {
    Null,
    Undefined,
    Bool(bool),
    Number(f64),
    Str(String),
    /// String literal kept as raw WTF-16 units (lone surrogates).
    StrUnits(Vec<u16>),
    Ident(String),
    This,
    /// `new.target` meta-property (ES2015 §12.3.8.1).
    NewTarget,
    Unary {
        op: UnaryOp,
        expr: Box<Expr>,
    },
    Binary {
        op: BinOp,
        lhs: Box<Expr>,
        rhs: Box<Expr>,
    },
    Logical {
        op: LogicalOp,
        lhs: Box<Expr>,
        rhs: Box<Expr>,
    },
    Assign {
        target: AssignTarget,
        op: AssignOp,
        value: Box<Expr>,
    },
    DestructureAssign {
        target: Box<Expr>,
        value: Box<Expr>,
    },
    Update {
        target: AssignTarget,
        increment: bool,
        prefix: bool,
    },
    Conditional {
        cond: Box<Expr>,
        then_expr: Box<Expr>,
        else_expr: Box<Expr>,
    },
    Call {
        callee: Box<Expr>,
        args: Vec<Expr>,
    },
    New {
        callee: Box<Expr>,
        args: Vec<Expr>,
    },
    SuperCall {
        args: Vec<Expr>,
    },
    SuperMember {
        prop: String,
    },
    Member {
        object: Box<Expr>,
        prop: String,
    },
    Index {
        object: Box<Expr>,
        index: Box<Expr>,
    },
    Array(Vec<Expr>),
    Class {
        name: String,
        super_class: Option<Box<Expr>>,
        ctor: Option<FunctionAst>,
        methods: Vec<ClassMethod>,
    },
    /// Object literal computed property key (`{[expr]: value}`, §12.2.1).
    ObjectComputed {
        key: Box<Expr>,
        value: Box<Expr>,
    },
    /// Array literal spread element (`...expr`, ES2015 §12.2.1).
    Spread(Box<Expr>),
    /// Optional property access (`obj?.prop`, ES2020 §12.3.1).
    OptionalMember {
        object: Box<Expr>,
        prop: String,
    },
    /// Optional computed access (`obj?.[expr]`).
    OptionalIndex {
        object: Box<Expr>,
        index: Box<Expr>,
    },
    /// Generator yield expression (ECMA-262 §14.4).
    Yield(Option<Box<Expr>>),
    /// Optional call (`fn?.(args)`).
    OptionalCall {
        callee: Box<Expr>,
        args: Vec<Expr>,
    },
    /// `await expr` inside an async function (ES2017 §12.9).
    Await(Box<Expr>),
    /// Comma expression (`a, b`), evaluating operands left-to-right (§12.16).
    Sequence(Vec<Expr>),
    Object(Vec<(String, Expr)>),
    Func(FunctionAst),
}
