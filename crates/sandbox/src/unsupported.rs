#![forbid(unsafe_code)]
#![cfg(not(any(target_os = "linux", target_os = "macos", target_os = "windows")))]
//! Non-tier OS targets report Unsupported instead of pretending enforcement.

use crate::{SandboxError, SandboxMode, SandboxPolicy};

pub(super) fn apply(_policy: &SandboxPolicy) -> Result<SandboxMode, SandboxError> {
    Ok(SandboxMode::Unsupported)
}
