//! Result types shared by the Test262 runner and its phase helpers.
//!
//! Kept in their own module so `runner`, `negative` and `async_run` depend on
//! the data instead of on each other.

/// Result of one Test262 case (all variants folded into one status).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    Pass,
    Fail(String),
    /// Not executed because the host cannot support what the test needs.
    Skip(String),
    /// The harness itself failed (missing include, unreadable file, ...).
    Error(String),
    /// The execution budget ran out; the test may be non-terminating.
    Timeout(String),
}

impl Outcome {
    /// Short status label used by the summary and the report.
    pub fn label(&self) -> &'static str {
        match self {
            Self::Pass => "PASS",
            Self::Fail(_) => "FAIL",
            Self::Skip(_) => "SKIP",
            Self::Error(_) => "harness_error",
            Self::Timeout(_) => "TIMEOUT",
        }
    }

    /// Detail for FAIL/SKIP/ERROR/TIMEOUT, empty for PASS.
    pub fn message(&self) -> &str {
        match self {
            Self::Pass => "",
            Self::Fail(message)
            | Self::Skip(message)
            | Self::Error(message)
            | Self::Timeout(message) => message,
        }
    }
}

/// One case result, keyed by its path relative to `test/`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CaseResult {
    pub case: String,
    pub outcome: Outcome,
}
