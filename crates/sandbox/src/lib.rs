#![forbid(unsafe_code)]

use std::fmt;
use std::path::{Path, PathBuf};

mod linux;
pub mod macos;
#[cfg(not(any(target_os = "linux", target_os = "macos", target_os = "windows")))]
mod unsupported;
pub mod windows;

pub use macos::build_sbpl_profile as build_macos_sbpl_profile;
pub use windows::{WindowsSandboxPolicy, build_policy as build_windows_policy};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SandboxMode {
    Enforced,

    BestEffort,

    Unsupported,
}

impl SandboxMode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Enforced => "enforced",
            Self::BestEffort => "best-effort",
            Self::Unsupported => "unsupported",
        }
    }
}

impl fmt::Display for SandboxMode {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.as_str())
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SandboxError {
    message: String,
}

impl SandboxError {
    pub fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
        }
    }

    pub fn message(&self) -> &str {
        &self.message
    }
}

impl fmt::Display for SandboxError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.message)
    }
}

impl std::error::Error for SandboxError {}

/// Applies renderer restrictions to the **current** process.
///
/// `scratch` is the only writable path granted; the running executable is granted execute.
/// `allow_network` keeps TCP/UDP unrestricted when the slot needs remote resources; otherwise
/// network rights are handled with no grant, which denies bind/connect.
pub fn apply_renderer_sandbox(
    scratch: &Path,
    allow_network: bool,
) -> Result<SandboxMode, SandboxError> {
    apply_renderer_sandbox_with_reads(scratch, allow_network, &[])
}

pub fn apply_renderer_sandbox_with_reads(
    scratch: &Path,
    allow_network: bool,
    reads: &[PathBuf],
) -> Result<SandboxMode, SandboxError> {
    #[cfg(target_os = "linux")]
    {
        linux::apply(scratch, allow_network, reads)
    }
    #[cfg(target_os = "macos")]
    {
        macos::apply(scratch, allow_network, reads)
    }
    #[cfg(target_os = "windows")]
    {
        windows::apply(scratch, allow_network, reads)
    }
    #[cfg(not(any(target_os = "linux", target_os = "macos", target_os = "windows")))]
    {
        let _ = reads;
        unsupported::apply(scratch, allow_network)
    }
}

pub fn unix_socket_connect_restriction_supported() -> bool {
    #[cfg(target_os = "linux")]
    {
        linux::resolve_unix_right_supported()
    }
    #[cfg(not(target_os = "linux"))]
    {
        false
    }
}

pub fn render_security_matrix() -> &'static str {
    "linux: enforced; macos: enforced; windows: enforced"
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matrix_is_visible_across_three_tier_platforms() {
        assert_eq!(
            render_security_matrix(),
            "linux: enforced; macos: enforced; windows: enforced"
        );
    }

    #[test]
    fn mode_tokens_are_stable() {
        assert_eq!(SandboxMode::Enforced.as_str(), "enforced");
        assert_eq!(SandboxMode::BestEffort.as_str(), "best-effort");
        assert_eq!(SandboxMode::Unsupported.as_str(), "unsupported");
    }
}
