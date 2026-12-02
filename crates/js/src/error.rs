use std::fmt;

/// Everything that can go wrong evaluating JavaScript or using the DOM bindings.
#[derive(Debug)]
pub enum JsError {
    FeatureDisabled,

    Syntax(String),

    Runtime(String),

    Budget(String),
    /// A DOM operation failed (stale `NodeId`, hierarchy violation, ...).
    Dom(String),

    Internal(String),
    /// ES module resolution failed (specifier could not be mapped to a URL).
    ModuleNotFound(String),

    ModuleSyntax(String),

    ModuleExport(String),

    ModuleCycle(String),

    ModuleDepth(String),

    ModuleBudget(String),
    /// Invalid import map (JSON syntax or unsupported shape).
    ImportMap(String),

    ImportMapBlocked(String),

    DynamicImport(String),

    TopLevelAwait(String),
}

impl JsError {
    #[cfg(feature = "js")]
    pub(crate) fn classify(message: &str) -> Self {
        let lower = message.to_ascii_lowercase();
        if lower.contains("loop iteration limit")
            || lower.contains("runtime limit")
            || lower.contains("runtimelimiterror")
            || lower.contains("iteration loops")
            || lower.contains("stack size")
            || lower.contains("maximum call stack")
            || lower.contains("recursion")
        {
            return Self::Budget(message.to_string());
        }
        if lower.contains("syntaxerror") || lower.contains("syntax error") {
            return Self::Syntax(message.to_string());
        }
        Self::Runtime(message.to_string())
    }
}

impl fmt::Display for JsError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::FeatureDisabled => write!(
                f,
                "the JavaScript runtime is disabled (build with the `js` feature)"
            ),
            Self::Syntax(message) => write!(f, "SyntaxError: {message}"),
            Self::Runtime(message) => write!(f, "JavaScript error: {message}"),
            Self::Budget(message) => write!(f, "JavaScript budget exceeded: {message}"),
            Self::Dom(message) => write!(f, "DOM error: {message}"),
            Self::Internal(message) => write!(f, "JavaScript runtime error: {message}"),
            Self::ModuleNotFound(message) => write!(f, "module not found: {message}"),
            Self::ModuleSyntax(message) => write!(f, "module syntax error: {message}"),
            Self::ModuleExport(message) => write!(f, "module export missing: {message}"),
            Self::ModuleCycle(message) => write!(f, "circular module dependency: {message}"),
            Self::ModuleDepth(message) => write!(f, "module graph too deep: {message}"),
            Self::ModuleBudget(message) => write!(f, "module graph too large: {message}"),
            Self::ImportMap(message) => write!(f, "import map error: {message}"),
            Self::ImportMapBlocked(message) => write!(f, "import map blocked: {message}"),
            Self::DynamicImport(message) => write!(f, "dynamic import error: {message}"),
            Self::TopLevelAwait(message) => write!(f, "top-level await unsupported: {message}"),
        }
    }
}

impl std::error::Error for JsError {}
