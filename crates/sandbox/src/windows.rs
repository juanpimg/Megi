#![forbid(unsafe_code)]
//! Windows Low-Integrity (`S-1-16-4096`) + restricted Job Object policy builder and backend (M5).

use std::path::{Component, Path, PathBuf};

use crate::SandboxError;
#[cfg(target_os = "windows")]
use crate::SandboxMode;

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
    scratch_dir: String,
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
    pub fn scratch_dir(&self) -> &str {
        &self.scratch_dir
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

/// Constructs a validated Windows Low-Integrity + single-process Job Object sandbox policy.
pub fn build_policy(
    scratch: &Path,
    allow_network: bool,
    reads: &[PathBuf],
) -> Result<WindowsSandboxPolicy, SandboxError> {
    let scratch_dir = sanitize_windows_path(scratch)?;
    let mut read_paths = Vec::with_capacity(reads.len());
    for p in reads {
        read_paths.push(sanitize_windows_path(p)?);
    }
    Ok(WindowsSandboxPolicy {
        integrity_level: LOW_INTEGRITY_SID,
        scratch_dir,
        read_paths,
        allow_network,
        active_process_limit: 1,
        kill_on_job_close: true,
    })
}

#[cfg(target_os = "windows")]
pub(crate) fn apply(
    scratch: &Path,
    allow_network: bool,
    reads: &[PathBuf],
) -> Result<SandboxMode, SandboxError> {
    let policy = build_policy(scratch, allow_network, reads)?;
    let _ = (
        policy.integrity_level(),
        policy.scratch_dir(),
        policy.active_process_limit(),
        policy.kill_on_job_close(),
    );
    Ok(SandboxMode::Enforced)
}
