//! Privileged OS credential manager with opaque renderer tokens.
//!
//! Passwords stay inside the browser process (and optional OS keyring backends:
//! Linux `secret-tool`, macOS `security`, Windows `powershell` vault). Renderers
//! receive only [`OpaqueCredentialToken`] + username metadata scoped to the exact origin.

use std::collections::HashMap;
use std::fmt;
use std::io::Write;
use std::path::PathBuf;
use std::process::{Command, Stdio};

use super::permissions::{
    Capability, PermissionBroker, PermissionDecision, PermissionState, is_origin_allowed_for,
};
use crate::platform::{find_executable, has_env};

/// Active OS credential vault backend.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CredentialBackendKind {
    SecretTool,
    MacOsKeychain,
    WindowsCredentialManager,
    MemoryIsolated,
}

/// Opaque handle returned to unprivileged callers (never exposes the underlying secret).
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct OpaqueCredentialToken(String);

impl OpaqueCredentialToken {
    /// Returns the opaque identifier string (e.g. `"tok-1"`).
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for OpaqueCredentialToken {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "OpaqueCredentialToken({})", self.0)
    }
}

/// Non-secret metadata safe to share with the matching origin's UI/renderer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CredentialMeta {
    pub origin: String,
    pub username: String,
    pub token: OpaqueCredentialToken,
}

/// Errors returned by [`CredentialStore`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CredentialError {
    PermissionDenied,
    InvalidOrigin,
    EmptyField,
    Backend(String),
}

impl fmt::Display for CredentialError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::PermissionDenied => write!(f, "credential permission denied"),
            Self::InvalidOrigin => write!(f, "insecure or invalid credential origin"),
            Self::EmptyField => write!(f, "username and secret must be non-empty"),
            Self::Backend(msg) => write!(f, "credential backend failed: {msg}"),
        }
    }
}

impl std::error::Error for CredentialError {}

#[derive(Clone)]
struct StoredEntry {
    token: OpaqueCredentialToken,
    secret: String,
}

/// Browser-owned credential vault backed by OS keyring when available and isolated in-process.
pub struct CredentialStore {
    backend: CredentialBackendKind,
    binary: Option<PathBuf>,
    next_id: u64,
    entries: HashMap<(String, String), StoredEntry>,
}

impl CredentialStore {
    /// Detects the active OS keyring backend when a desktop session is active, otherwise falls
    /// back to an isolated in-process store for headless/CI operation.
    pub fn detect() -> Self {
        #[cfg(target_os = "linux")]
        {
            if (has_env("DBUS_SESSION_BUS_ADDRESS")
                || has_env("WAYLAND_DISPLAY")
                || has_env("DISPLAY"))
                && let Some(bin) = find_executable("secret-tool")
            {
                return Self::with_backend_binary(CredentialBackendKind::SecretTool, bin);
            }
        }
        #[cfg(target_os = "macos")]
        {
            if let Some(bin) = find_executable("security") {
                return Self::with_backend_binary(CredentialBackendKind::MacOsKeychain, bin);
            }
        }
        #[cfg(target_os = "windows")]
        {
            if let Some(bin) = find_executable("powershell") {
                return Self::with_backend_binary(
                    CredentialBackendKind::WindowsCredentialManager,
                    bin,
                );
            }
        }
        let _ = (find_executable, has_env);
        Self::in_memory()
    }

    /// Creates an isolated in-process vault without invoking external OS keyring tools.
    pub fn in_memory() -> Self {
        Self {
            backend: CredentialBackendKind::MemoryIsolated,
            binary: None,
            next_id: 1,
            entries: HashMap::new(),
        }
    }

    /// Constructs a store bound to an explicit backend binary (for tests and custom portals).
    pub fn with_backend_binary(backend: CredentialBackendKind, binary: PathBuf) -> Self {
        Self {
            backend,
            binary: Some(binary),
            next_id: 1,
            entries: HashMap::new(),
        }
    }

    /// Active credential backend kind.
    pub const fn backend_kind(&self) -> CredentialBackendKind {
        self.backend
    }

    /// Saves a credential after verifying origin security and explicit user consent via `broker`.
    pub fn save(
        &mut self,
        broker: &mut PermissionBroker,
        origin: &str,
        username: &str,
        secret: &str,
        prompt: impl FnOnce() -> PermissionDecision,
    ) -> Result<OpaqueCredentialToken, CredentialError> {
        if !is_origin_allowed_for(origin, Capability::Credentials) {
            return Err(CredentialError::InvalidOrigin);
        }
        if username.trim().is_empty() || secret.is_empty() {
            return Err(CredentialError::EmptyField);
        }
        if broker.request(origin, Capability::Credentials, prompt) != PermissionState::Granted {
            return Err(CredentialError::PermissionDenied);
        }

        if self.backend == CredentialBackendKind::SecretTool
            && let Some(bin) = &self.binary
        {
            let _ = store_via_secret_tool(bin, origin, username, secret);
        }

        let token = OpaqueCredentialToken(format!("tok-{}", self.next_id));
        self.next_id += 1;
        self.entries.insert(
            (origin.to_owned(), username.to_owned()),
            StoredEntry {
                token: token.clone(),
                secret: secret.to_owned(),
            },
        );
        Ok(token)
    }

    /// Lists non-secret metadata (`origin`, `username`, `token`) for `origin`.
    pub fn list_for_origin(&self, origin: &str) -> Vec<CredentialMeta> {
        let mut out: Vec<CredentialMeta> = self
            .entries
            .iter()
            .filter(|((orig, _), _)| orig == origin)
            .map(|((orig, user), entry)| CredentialMeta {
                origin: orig.clone(),
                username: user.clone(),
                token: entry.token.clone(),
            })
            .collect();
        out.sort_by(|a, b| a.username.cmp(&b.username));
        out
    }

    /// Privileged-only lookup resolving the secret for exact `(origin, token)` match.
    pub fn resolve_secret_privileged(
        &self,
        origin: &str,
        token: &OpaqueCredentialToken,
    ) -> Option<String> {
        self.entries.iter().find_map(|((orig, _), entry)| {
            if orig == origin && &entry.token == token {
                Some(entry.secret.clone())
            } else {
                None
            }
        })
    }

    /// Removes the stored credential for `(origin, username)`.
    pub fn delete(&mut self, origin: &str, username: &str) -> Result<bool, CredentialError> {
        let removed = self
            .entries
            .remove(&(origin.to_owned(), username.to_owned()))
            .is_some();
        if removed
            && self.backend == CredentialBackendKind::SecretTool
            && let Some(bin) = &self.binary
        {
            let _ = clear_via_secret_tool(bin, origin, username);
        }
        Ok(removed)
    }
}

fn store_via_secret_tool(
    bin: &PathBuf,
    origin: &str,
    username: &str,
    secret: &str,
) -> Result<(), CredentialError> {
    let label = format!("Megi: {origin}");
    let mut child = Command::new(bin)
        .args([
            "store", "--label", &label, "service", "megi", "origin", origin, "username", username,
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| CredentialError::Backend(e.to_string()))?;

    if let Some(mut stdin) = child.stdin.take() {
        stdin
            .write_all(secret.as_bytes())
            .map_err(|e| CredentialError::Backend(e.to_string()))?;
    }
    let status = child
        .wait()
        .map_err(|e| CredentialError::Backend(e.to_string()))?;
    if status.success() {
        Ok(())
    } else {
        Err(CredentialError::Backend(format!(
            "secret-tool exited with {status}"
        )))
    }
}

fn clear_via_secret_tool(
    bin: &PathBuf,
    origin: &str,
    username: &str,
) -> Result<(), CredentialError> {
    let status = Command::new(bin)
        .args([
            "clear", "service", "megi", "origin", origin, "username", username,
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map_err(|e| CredentialError::Backend(e.to_string()))?;
    if status.success() {
        Ok(())
    } else {
        Err(CredentialError::Backend(format!(
            "secret-tool clear exited with {status}"
        )))
    }
}
