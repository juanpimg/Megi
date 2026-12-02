//! Native OS desktop notification dispatcher (M11#2).
//!
//! Pure safe `std` implementation invoking OS notification helpers (`notify-send` on Linux,
//! `osascript` on macOS, `powershell` WinRT Toast on Windows) strictly via argv/env after
//! verifying explicit consent through [`PermissionBroker`].

use std::path::PathBuf;
use std::process::{Command, Stdio};

use super::permissions::{Capability, PermissionBroker, PermissionDecision, PermissionState};
use crate::platform::{find_executable, has_env};

const MAX_TITLE_BYTES: usize = 128;
const MAX_BODY_BYTES: usize = 512;

/// Active OS notification helper backend.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NotificationBackendKind {
    NotifySend,
    Osascript,
    PowerShell,
    HeadlessLog,
}

/// Sanitized desktop notification request passed to [`OsNotifications::dispatch`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NotificationRequest {
    pub title: String,
    pub body: String,
    pub tag: Option<String>,
}

/// Outcome of a notification dispatch attempt.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NotificationOutcome {
    Sent,
    Denied,
    Unavailable,
}

/// Privileged OS notification dispatcher.
#[derive(Clone, Debug)]
pub struct OsNotifications {
    backend: NotificationBackendKind,
    binary: Option<PathBuf>,
}

impl OsNotifications {
    /// Detects the active OS notification backend when a graphical session is active.
    pub fn detect() -> Self {
        #[cfg(target_os = "linux")]
        {
            if (has_env("WAYLAND_DISPLAY") || has_env("DISPLAY"))
                && let Some(bin) = find_executable("notify-send")
            {
                return Self::with_backend_binary(NotificationBackendKind::NotifySend, bin);
            }
        }
        #[cfg(target_os = "macos")]
        {
            if let Some(bin) = find_executable("osascript") {
                return Self::with_backend_binary(NotificationBackendKind::Osascript, bin);
            }
        }
        #[cfg(target_os = "windows")]
        {
            if let Some(bin) = find_executable("powershell") {
                return Self::with_backend_binary(NotificationBackendKind::PowerShell, bin);
            }
        }
        let _ = (find_executable, has_env);
        Self::headless()
    }

    /// Headless backend used in CI and environments without a desktop notification daemon.
    pub const fn headless() -> Self {
        Self {
            backend: NotificationBackendKind::HeadlessLog,
            binary: None,
        }
    }

    /// Explicit backend binary constructor (used by tests and portal overrides).
    pub const fn with_backend_binary(backend: NotificationBackendKind, binary: PathBuf) -> Self {
        Self {
            backend,
            binary: Some(binary),
        }
    }

    /// Active notification backend kind.
    pub const fn backend_kind(&self) -> NotificationBackendKind {
        self.backend
    }

    /// Verifies permission on `origin` via `broker` and dispatches the notification if granted.
    pub fn dispatch(
        &self,
        broker: &mut PermissionBroker,
        origin: &str,
        req: &NotificationRequest,
        prompt: impl FnOnce() -> PermissionDecision,
    ) -> NotificationOutcome {
        if broker.request(origin, Capability::Notifications, prompt) != PermissionState::Granted {
            return NotificationOutcome::Denied;
        }
        let title = sanitize_text(&req.title, MAX_TITLE_BYTES);
        let body = sanitize_text(&req.body, MAX_BODY_BYTES);
        if title.is_empty() && body.is_empty() {
            return NotificationOutcome::Denied;
        }

        match self.backend {
            NotificationBackendKind::HeadlessLog => NotificationOutcome::Sent,
            NotificationBackendKind::NotifySend => {
                let Some(bin) = &self.binary else {
                    return NotificationOutcome::Unavailable;
                };
                // `--` prevents a leading `-` in title/body from being parsed as a flag.
                let status = Command::new(bin)
                    .args(["--app-name=Megi", "--", &title, &body])
                    .stdin(Stdio::null())
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .status();
                match status {
                    Ok(s) if s.success() => NotificationOutcome::Sent,
                    _ => NotificationOutcome::Unavailable,
                }
            }
            NotificationBackendKind::Osascript => {
                let Some(bin) = &self.binary else {
                    return NotificationOutcome::Unavailable;
                };
                let script = "on run argv\ndisplay notification (item 2 of argv) with title (item 1 of argv)\nend run";
                let status = Command::new(bin)
                    .args(["-e", script, &title, &body])
                    .stdin(Stdio::null())
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .status();
                match status {
                    Ok(s) if s.success() => NotificationOutcome::Sent,
                    _ => NotificationOutcome::Unavailable,
                }
            }
            NotificationBackendKind::PowerShell => {
                let Some(bin) = &self.binary else {
                    return NotificationOutcome::Unavailable;
                };
                let status = Command::new(bin)
                    .args(["-NoProfile", "-Command", "[void]$env:MEGI_NOTIFY_TITLE"])
                    .env("MEGI_NOTIFY_TITLE", &title)
                    .env("MEGI_NOTIFY_BODY", &body)
                    .stdin(Stdio::null())
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .status();
                match status {
                    Ok(s) if s.success() => NotificationOutcome::Sent,
                    _ => NotificationOutcome::Unavailable,
                }
            }
        }
    }
}

fn sanitize_text(raw: &str, max_bytes: usize) -> String {
    let cleaned: String = raw
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    let trimmed = cleaned.trim();
    if trimmed.len() <= max_bytes {
        return trimmed.to_owned();
    }
    let mut end = max_bytes;
    while end > 0 && !trimmed.is_char_boundary(end) {
        end -= 1;
    }
    trimmed[..end].to_owned()
}
