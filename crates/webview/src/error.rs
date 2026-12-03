//! Errors surfaced to an embedding host.

use super::RenderError;
use std::fmt;

/// Errors surfaced to an embedding host.
#[derive(Debug)]
pub enum WebError {
    /// The requested viewport was rejected by the renderer.
    Render(RenderError),
    /// The navigation target could not be rendered.
    Load(String),
}

impl fmt::Display for WebError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Render(e) => write!(f, "invalid viewport: {e}"),
            Self::Load(msg) => write!(f, "load failed: {msg}"),
        }
    }
}

impl std::error::Error for WebError {}
