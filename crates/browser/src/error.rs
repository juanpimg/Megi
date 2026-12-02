use std::fmt;

#[derive(Debug)]
pub enum ShellError {
    Usage(String),
    /// The render pipeline failed (bad URL, network error, limits, ...).
    Render(megi_webview::render::RenderError),

    Io {
        path: String,
        reason: String,
    },

    Window(String),
}

impl fmt::Display for ShellError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Usage(message) => write!(f, "{message}"),
            Self::Render(error) => write!(f, "render error: {error}"),
            Self::Io { path, reason } => write!(f, "I/O error on {path}: {reason}"),
            Self::Window(message) => write!(f, "window error: {message}"),
        }
    }
}

impl std::error::Error for ShellError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Render(error) => Some(error),
            _ => None,
        }
    }
}

impl From<megi_webview::render::RenderError> for ShellError {
    fn from(error: megi_webview::render::RenderError) -> Self {
        Self::Render(error)
    }
}
