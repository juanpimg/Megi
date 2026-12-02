//! Real-time OS capability matrix builder for M11.

use super::credentials::{CredentialBackendKind, CredentialStore};
use super::permissions::{Capability, CapabilityStatus};
use crate::platform::{DialogBackendKind, OsDialogs, find_executable};

/// Single row of the OS native capability matrix.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CapabilityMatrixEntry {
    pub capability: Capability,
    pub status: CapabilityStatus,
    pub backend: String,
    pub note: String,
}

/// Measured capabilities on the host operating system.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NativeCapabilityMatrix {
    os: &'static str,
    entries: Vec<CapabilityMatrixEntry>,
}

impl NativeCapabilityMatrix {
    /// Target OS identifier (`"linux"`, `"macos"`, `"windows"`, ...).
    pub const fn os(&self) -> &'static str {
        self.os
    }

    /// Measured entries for all 6 capabilities in [`Capability::ALL`].
    pub fn entries(&self) -> &[CapabilityMatrixEntry] {
        &self.entries
    }
}

/// Probes installed OS integration backends and builds the honest capability matrix.
pub fn current_os_matrix() -> NativeCapabilityMatrix {
    let dialogs = OsDialogs::detect();
    let (picker_status, picker_backend) = match dialogs.backend() {
        DialogBackendKind::Zenity => (CapabilityStatus::Enforced, "zenity"),
        DialogBackendKind::Kdialog => (CapabilityStatus::Enforced, "kdialog"),
        DialogBackendKind::Osascript => (CapabilityStatus::Enforced, "osascript"),
        DialogBackendKind::PowerShell => (CapabilityStatus::Enforced, "powershell"),
        DialogBackendKind::Unavailable => (CapabilityStatus::BestEffort, "headless-fallback"),
    };

    let creds = CredentialStore::detect();
    let (cred_status, cred_backend) = match creds.backend_kind() {
        CredentialBackendKind::SecretTool => (CapabilityStatus::Enforced, "secret-tool"),
        CredentialBackendKind::MacOsKeychain => (CapabilityStatus::Enforced, "keychain"),
        CredentialBackendKind::WindowsCredentialManager => {
            (CapabilityStatus::Enforced, "win-vault")
        }
        CredentialBackendKind::MemoryIsolated => (CapabilityStatus::Enforced, "memory-isolated"),
    };

    let notify_status = if find_executable("notify-send").is_some() {
        (CapabilityStatus::Enforced, "notify-send")
    } else {
        (CapabilityStatus::BestEffort, "headless-log")
    };

    let deep_link_status = if find_executable("xdg-mime").is_some() {
        (CapabilityStatus::Enforced, "xdg-mime + parser")
    } else {
        (CapabilityStatus::Enforced, "parser + desktop-entry")
    };

    let printer = super::printing::OsPrinter::detect();
    let print_backend = match printer.backend_kind() {
        super::printing::PrintBackendKind::CupsLp => "lp + megi-pdf",
        super::printing::PrintBackendKind::MacOsLpr => "lpr + megi-pdf",
        super::printing::PrintBackendKind::WindowsShellPrint => "shell + megi-pdf",
        super::printing::PrintBackendKind::HeadlessPdf => "megi-pdf",
    };

    let entries = vec![
        CapabilityMatrixEntry {
            capability: Capability::FilePicker,
            status: picker_status,
            backend: picker_backend.to_owned(),
            note: "PermissionBroker + C:\\fakepath DOM reflection".to_owned(),
        },
        CapabilityMatrixEntry {
            capability: Capability::Credentials,
            status: cred_status,
            backend: cred_backend.to_owned(),
            note: "Privileged CredentialStore; opaque tokens only to renderer".to_owned(),
        },
        CapabilityMatrixEntry {
            capability: Capability::Notifications,
            status: notify_status.0,
            backend: notify_status.1.to_owned(),
            note: "PermissionBroker + OS notify-send + Notification JS API".to_owned(),
        },
        CapabilityMatrixEntry {
            capability: Capability::Permissions,
            status: CapabilityStatus::Enforced,
            backend: "PermissionBroker".to_owned(),
            note: "Host PermissionBroker + navigator.permissions.query()".to_owned(),
        },
        CapabilityMatrixEntry {
            capability: Capability::DeepLinks,
            status: deep_link_status.0,
            backend: deep_link_status.1.to_owned(),
            note: "megi:// parser + XDG .html/.desktop registration".to_owned(),
        },
        CapabilityMatrixEntry {
            capability: Capability::Printing,
            status: CapabilityStatus::Enforced,
            backend: print_backend.to_owned(),
            note: "window.print() + deterministic PDF 1.4 / OS spooler".to_owned(),
        },
    ];

    NativeCapabilityMatrix {
        os: std::env::consts::OS,
        entries,
    }
}
