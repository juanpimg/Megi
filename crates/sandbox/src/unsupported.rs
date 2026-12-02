#![forbid(unsafe_code)]
#![cfg(not(any(target_os = "linux", target_os = "macos", target_os = "windows")))]
//! Non-tier OS targets report Unsupported instead of pretending enforcement.

use crate::{SandboxError, SandboxMode};
use std::path::Path;

pub(super) fn apply(_scratch: &Path, _allow_network: bool) -> Result<SandboxMode, SandboxError> {
    Ok(SandboxMode::Unsupported)
}
