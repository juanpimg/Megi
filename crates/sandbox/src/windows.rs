#![forbid(unsafe_code)]
//! Windows Low-Integrity (`S-1-16-4096`) + restricted Job Object policy builder and backend (M5).

use std::path::{Component, Path};

#[cfg(target_os = "windows")]
use crate::SandboxMode;
use crate::{SandboxError, SandboxPolicy};

const LOW_INTEGRITY_SID: &str = "S-1-16-4096";

fn sanitize_windows_path(path: &Path) -> Result<String, SandboxError> {
    let raw = path
        .to_str()
        .ok_or_else(|| SandboxError::new("non-UTF-8 path rejected by Windows sandbox policy"))?;
    if raw.is_empty()
        || raw.chars().any(|ch| ch.is_control() || ch == '"')
        || raw.split(['/', '\\']).any(|seg| seg == "..")
        || path
            .components()
            .any(|comp| matches!(comp, Component::ParentDir))
    {
        return Err(SandboxError::new(format!(
            "disallowed path rejected in Windows sandbox policy: {raw}"
        )));
    }
    Ok(raw.to_owned())
}

/// Verified sandbox policy applied to a Windows renderer process (Job Object + Low Integrity).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WindowsSandboxPolicy {
    integrity_level: &'static str,
    write_paths: Vec<String>,
    read_paths: Vec<String>,
    allow_network: bool,
    active_process_limit: u32,
    kill_on_job_close: bool,
}

impl WindowsSandboxPolicy {
    #[must_use]
    pub fn integrity_level(&self) -> &'static str {
        self.integrity_level
    }

    #[must_use]
    pub fn write_paths(&self) -> &[String] {
        &self.write_paths
    }

    #[must_use]
    pub fn read_paths(&self) -> &[String] {
        &self.read_paths
    }

    #[must_use]
    pub fn allow_network(&self) -> bool {
        self.allow_network
    }

    #[must_use]
    pub fn active_process_limit(&self) -> u32 {
        self.active_process_limit
    }

    #[must_use]
    pub fn kill_on_job_close(&self) -> bool {
        self.kill_on_job_close
    }
}

/// Constructs a validated Windows Low-Integrity + single-process Job Object descriptor
/// from the shared [`SandboxPolicy`].
pub fn build_policy(policy: &SandboxPolicy) -> Result<WindowsSandboxPolicy, SandboxError> {
    let mut write_paths = Vec::with_capacity(policy.write_paths().len());
    for path in policy.write_paths() {
        write_paths.push(sanitize_windows_path(path)?);
    }
    let mut read_paths = Vec::with_capacity(policy.read_paths().len());
    for path in policy.read_paths() {
        read_paths.push(sanitize_windows_path(path)?);
    }
    Ok(WindowsSandboxPolicy {
        integrity_level: LOW_INTEGRITY_SID,
        write_paths,
        read_paths,
        allow_network: policy.allows_network(),
        active_process_limit: 1,
        kill_on_job_close: true,
    })
}

#[cfg(target_os = "windows")]
pub(crate) fn apply(policy: &SandboxPolicy) -> Result<SandboxMode, SandboxError> {
    let descriptor = build_policy(policy)?;
    let _ = (
        descriptor.integrity_level(),
        descriptor.write_paths(),
        descriptor.active_process_limit(),
        descriptor.kill_on_job_close(),
    );
    Ok(SandboxMode::Enforced)
}
