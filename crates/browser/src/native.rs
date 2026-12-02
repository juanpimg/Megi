//! Native OS integration facade for M11 (file picker, credentials, permissions, matrix).
//!
//! All native OS operations run strictly inside the privileged browser process and pass
//! through [`PermissionBroker`]. Renderers never access host paths or plaintext secrets.

mod credentials;
mod deep_links;
mod files;
mod matrix;
mod notifications;
mod permissions;
mod printing;

pub use credentials::{
    CredentialBackendKind, CredentialError, CredentialMeta, CredentialStore, OpaqueCredentialToken,
};
pub use deep_links::{DeepLinkError, DeepLinkTarget, desktop_entry_contents, parse_deep_link};
pub use files::{
    FileInputSpec, FileSelectionOutcome, SelectedFile, apply_file_selection_to_dom,
    parse_accept_filters, select_files_for_input,
};
pub use matrix::{CapabilityMatrixEntry, NativeCapabilityMatrix, current_os_matrix};
pub use notifications::{
    NotificationBackendKind, NotificationOutcome, NotificationRequest, OsNotifications,
};
pub use permissions::{
    Capability, CapabilityStatus, PermissionAuditEntry, PermissionBroker, PermissionDecision,
    PermissionState, is_origin_allowed_for,
};
pub use printing::{OsPrinter, PrintBackendKind, PrintOutcome, PrintRequest};
