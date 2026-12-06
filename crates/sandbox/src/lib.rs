#![forbid(unsafe_code)]
//! Renderer sandbox policy selector (M3#4).
//!
//! The parent process never uses `pre_exec`: enforcement is applied by the renderer itself,
//! immediately after `execve` and before any untrusted IPC message is read. On Linux this is
//! backed by Landlock; macOS and Windows report `Unsupported` until M5.

use std::ffi::OsString;
use std::fmt;
use std::path::{Path, PathBuf};

mod linux;
pub mod macos;
mod policy;
#[cfg(not(any(target_os = "linux", target_os = "macos", target_os = "windows")))]
mod unsupported;
pub mod windows;

pub use macos::build_sbpl_profile as build_macos_sbpl_profile;
pub use policy::{
    ENV_ALLOW_NETWORK, ENV_CAPABILITIES, ENV_READ_COUNT, ENV_ROLE, ENV_WRITE_COUNT,
    SandboxCapabilities, SandboxPolicy, SandboxRole,
};
pub use windows::{WindowsSandboxPolicy, build_policy as build_windows_policy};

/// Enforcement level actually obtained by the renderer (never inferred from the target OS).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SandboxMode {
    /// Every requested restriction was accepted by the kernel.
    Enforced,
    /// Some restrictions were dropped by kernel compatibility handling.
    BestEffort,
    /// No OS enforcement is available in this build/target.
    Unsupported,
}

impl SandboxMode {
    /// Stable lowercase token used in IPC reports and generated evidence.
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

/// Why the renderer could not obtain a real sandbox. Displayable in reports.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SandboxError {
    message: String,
}

impl SandboxError {
    /// Creates an error carrying a human-readable cause.
    pub fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
        }
    }

    /// Returns the cause text.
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

/// Applies `policy` to the **current** process.
///
/// On Linux the renderer installs its own Landlock ruleset after `execve`; the
/// parent never uses `pre_exec`. This is a free function so the policy type stays
/// a leaf: the crate root owns the dispatch to the per-OS backends.
pub fn apply_sandbox(policy: &SandboxPolicy) -> Result<SandboxMode, SandboxError> {
    #[cfg(target_os = "linux")]
    {
        linux::apply(policy)
    }
    #[cfg(target_os = "macos")]
    {
        macos::apply(policy)
    }
    #[cfg(target_os = "windows")]
    {
        windows::apply(policy)
    }
    #[cfg(not(any(target_os = "linux", target_os = "macos", target_os = "windows")))]
    {
        unsupported::apply(policy)
    }
}

/// Everything the launcher needs for `policy`: the environment that carries it to
/// the helper plus the platform-specific descriptor.
pub fn prepare_launch(policy: &SandboxPolicy) -> Result<LaunchPreparation, SandboxError> {
    Ok(LaunchPreparation {
        env: policy.launch_env(),
        platform: platform_launch(policy)?,
    })
}

fn platform_launch(policy: &SandboxPolicy) -> Result<PlatformLaunch, SandboxError> {
    #[cfg(target_os = "linux")]
    {
        let _ = policy;
        // Landlock is installed by the helper itself; nothing else crosses execve.
        Ok(PlatformLaunch::HelperApplied)
    }
    #[cfg(target_os = "macos")]
    {
        Ok(PlatformLaunch::MacosSeatbelt(macos::build_sbpl_profile(
            policy,
        )?))
    }
    #[cfg(target_os = "windows")]
    {
        Ok(PlatformLaunch::Windows(windows::build_policy(policy)?))
    }
    #[cfg(not(any(target_os = "linux", target_os = "macos", target_os = "windows")))]
    {
        let _ = policy;
        Ok(PlatformLaunch::Unsupported)
    }
}

/// What the launcher needs to start a helper under a [`SandboxPolicy`].
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct LaunchPreparation {
    env: Vec<(OsString, OsString)>,
    platform: PlatformLaunch,
}

impl LaunchPreparation {
    /// Environment entries carrying the policy to the helper.
    #[must_use]
    pub fn env(&self) -> &[(OsString, OsString)] {
        &self.env
    }

    /// Platform-specific launch descriptor.
    #[must_use]
    pub fn platform(&self) -> &PlatformLaunch {
        &self.platform
    }
}

/// Platform-specific piece of a launch preparation.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum PlatformLaunch {
    /// Linux: the helper installs Landlock itself; the launcher adds nothing.
    HelperApplied,
    /// macOS: the SBPL profile for `sandbox-exec -p`.
    MacosSeatbelt(String),
    /// Windows: Low-Integrity token and Job Object descriptor.
    Windows(WindowsSandboxPolicy),
    /// This target has no measured OS sandbox.
    Unsupported,
}

/// Applies the renderer policy to the **current** process.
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

/// Like [`apply_renderer_sandbox`] with explicit read-only document paths supplied by the
/// parent. They are exact files, never whole directories, so other renderer scratch dirs
/// stay unreachable.
pub fn apply_renderer_sandbox_with_reads(
    scratch: &Path,
    allow_network: bool,
    reads: &[PathBuf],
) -> Result<SandboxMode, SandboxError> {
    let mut policy = SandboxPolicy::renderer(scratch, allow_network);
    for read in reads {
        policy = policy.read_only(read.clone());
    }
    apply_sandbox(&policy)
}

/// Whether this kernel can deny `connect(2)` to an AF_UNIX path via Landlock.
///
/// This needs `AccessFs::ResolveUnix` (Landlock ABI V9+). On older kernels the restriction
/// is not expressible, so negative probes must report `unsupported` instead of failing.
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

/// Static, serde-friendly security matrix published in reports.
///
/// Only Linux is measured by the production gate. macOS and Windows stay
/// `unsupported` until their runners measure real enforcement: the builders exist,
/// but an unmeasured claim is not evidence.
pub fn render_security_matrix() -> &'static str {
    "linux: enforced; macos: unsupported; windows: unsupported"
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matrix_reports_unmeasured_platforms_as_unsupported() {
        assert_eq!(
            render_security_matrix(),
            "linux: enforced; macos: unsupported; windows: unsupported"
        );
    }

    #[test]
    fn mode_tokens_are_stable() {
        assert_eq!(SandboxMode::Enforced.as_str(), "enforced");
        assert_eq!(SandboxMode::BestEffort.as_str(), "best-effort");
        assert_eq!(SandboxMode::Unsupported.as_str(), "unsupported");
    }
}
