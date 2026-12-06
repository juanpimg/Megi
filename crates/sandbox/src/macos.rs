#![forbid(unsafe_code)]
//! macOS Seatbelt (`sandbox-exec` / SBPL) policy builder and enforcement backend (M5).

use std::fmt::Write as _;
use std::path::{Component, Path};

#[cfg(target_os = "macos")]
use crate::SandboxMode;
use crate::{SandboxCapabilities, SandboxError, SandboxPolicy};

const BASE_SYSTEM_READS: &[&str] = &["/usr/lib", "/System/Library", "/dev/urandom", "/dev/null"];

fn sanitize_sbpl_path(path: &Path) -> Result<String, SandboxError> {
    let raw = path
        .to_str()
        .ok_or_else(|| SandboxError::new("non-UTF-8 path rejected by macOS sandbox policy"))?;
    if raw.is_empty()
        || raw
            .chars()
            .any(|ch| matches!(ch, '"' | '\\' | '\n' | '\r' | '\0'))
        || path
            .components()
            .any(|comp| matches!(comp, Component::ParentDir))
    {
        return Err(SandboxError::new(format!(
            "disallowed path rejected in macOS SBPL profile: {raw}"
        )));
    }
    Ok(raw.to_owned())
}

/// Builds a strict `(version 1) (deny default)` Seatbelt SBPL policy from `policy`:
/// writes are limited to its writable paths, reads to its read paths plus minimal system
/// runtime paths, and network access follows its network grant.
pub fn build_sbpl_profile(policy: &SandboxPolicy) -> Result<String, SandboxError> {
    let mut sbpl = String::with_capacity(512);
    sbpl.push_str("(version 1)\n(deny default)\n");
    if policy.capabilities().contains(SandboxCapabilities::EXECUTE) {
        sbpl.push_str("(allow process-exec)\n");
    }
    if policy
        .capabilities()
        .contains(SandboxCapabilities::SYSCTL_READ)
    {
        sbpl.push_str("(allow sysctl-read)\n");
    }
    for sys in BASE_SYSTEM_READS {
        let _ = writeln!(sbpl, "(allow file-read* (subpath \"{sys}\"))");
    }
    for read in policy.read_paths() {
        let safe = sanitize_sbpl_path(read)?;
        let _ = writeln!(sbpl, "(allow file-read* (literal \"{safe}\"))");
    }
    for write in policy.write_paths() {
        let safe = sanitize_sbpl_path(write)?;
        let _ = writeln!(sbpl, "(allow file-read* (subpath \"{safe}\"))");
        let _ = writeln!(sbpl, "(allow file-write* (subpath \"{safe}\"))");
    }
    if policy.allows_network() {
        sbpl.push_str("(allow network-outbound)\n");
    } else {
        sbpl.push_str("(deny network*)\n");
    }
    Ok(sbpl)
}

#[cfg(target_os = "macos")]
pub(crate) fn apply(policy: &SandboxPolicy) -> Result<SandboxMode, SandboxError> {
    let profile = build_sbpl_profile(policy)?;
    let status = std::process::Command::new("/usr/bin/sandbox-exec")
        .arg("-p")
        .arg(&profile)
        .arg("/usr/bin/true")
        .status()
        .map_err(|e| SandboxError::new(format!("sandbox-exec unavailable: {e}")))?;
    if !status.success() {
        return Err(SandboxError::new(format!(
            "macOS Seatbelt enforcement check failed with status {status}"
        )));
    }
    Ok(SandboxMode::Enforced)
}
