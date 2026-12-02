#![forbid(unsafe_code)]
//! macOS Seatbelt (`sandbox-exec` / SBPL) policy builder and enforcement backend (M5).

use std::fmt::Write as _;
use std::path::{Component, Path, PathBuf};

use crate::SandboxError;
#[cfg(target_os = "macos")]
use crate::SandboxMode;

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

/// Builds a strict `(version 1) (deny default)` Seatbelt SBPL policy restricting writes to
/// `scratch`, reads to `reads` plus minimal system runtime paths, and network access unless
/// `allow_network` is `true`.
pub fn build_sbpl_profile(
    scratch: &Path,
    allow_network: bool,
    reads: &[PathBuf],
) -> Result<String, SandboxError> {
    let scratch_str = sanitize_sbpl_path(scratch)?;
    let mut sbpl = String::with_capacity(512);
    sbpl.push_str("(version 1)\n(deny default)\n(allow process-exec)\n(allow sysctl-read)\n");
    for sys in BASE_SYSTEM_READS {
        let _ = writeln!(sbpl, "(allow file-read* (subpath \"{sys}\"))");
    }
    for read in reads {
        let safe = sanitize_sbpl_path(read)?;
        let _ = writeln!(sbpl, "(allow file-read* (literal \"{safe}\"))");
    }
    let _ = writeln!(sbpl, "(allow file-read* (subpath \"{scratch_str}\"))");
    let _ = writeln!(sbpl, "(allow file-write* (subpath \"{scratch_str}\"))");
    if allow_network {
        sbpl.push_str("(allow network-outbound)\n");
    } else {
        sbpl.push_str("(deny network*)\n");
    }
    Ok(sbpl)
}

#[cfg(target_os = "macos")]
pub(crate) fn apply(
    scratch: &Path,
    allow_network: bool,
    reads: &[PathBuf],
) -> Result<SandboxMode, SandboxError> {
    let profile = build_sbpl_profile(scratch, allow_network, reads)?;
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
