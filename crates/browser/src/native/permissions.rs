use std::collections::HashMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Capability {
    FilePicker,
    Credentials,
    Notifications,
    Permissions,
    DeepLinks,
    Printing,
}

impl Capability {
    pub const ALL: [Self; 6] = [
        Self::FilePicker,
        Self::Credentials,
        Self::Notifications,
        Self::Permissions,
        Self::DeepLinks,
        Self::Printing,
    ];

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::FilePicker => "file_picker",
            Self::Credentials => "credentials",
            Self::Notifications => "notifications",
            Self::Permissions => "permissions",
            Self::DeepLinks => "deep_links",
            Self::Printing => "printing",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CapabilityStatus {
    Enforced,
    BestEffort,
    Unsupported,
}

impl CapabilityStatus {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Enforced => "enforced",
            Self::BestEffort => "best-effort",
            Self::Unsupported => "unsupported",
        }
    }
}

/// Persisted permission decision for `(origin, capability)` (W3C Permissions §4).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PermissionState {
    Prompt,
    Granted,
    Denied,
}

impl PermissionState {
    /// W3C Permissions API string representation (`"prompt"`, `"granted"`, `"denied"`).
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Prompt => "prompt",
            Self::Granted => "granted",
            Self::Denied => "denied",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PermissionDecision {
    Allow,
    Deny,
    Dismiss,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PermissionAuditEntry {
    pub origin: String,
    pub capability: Capability,
    pub outcome: PermissionState,
}

/// Validates whether `origin` is eligible to request `cap`.
///
/// Powerful capabilities (`Credentials`, `Notifications`, `Permissions`) require a
/// trustworthy origin (`https://` or loopback `http://`). Local actions (`FilePicker`,
/// `Printing`, `DeepLinks`) also permit standard `http://` and `file://` documents while
/// rejecting opaque `data:`, `javascript:`, `about:`, and `"null"` origins.
pub fn is_origin_allowed_for(origin: &str, cap: Capability) -> bool {
    let trimmed = origin.trim();
    if trimmed.is_empty() || trimmed.eq_ignore_ascii_case("null") {
        return false;
    }
    let lower = trimmed.to_ascii_lowercase();
    if lower.starts_with("javascript:") || lower.starts_with("data:") || lower.starts_with("about:")
    {
        return false;
    }
    let is_loopback = lower.starts_with("http://localhost")
        || lower.starts_with("http://127.0.0.1")
        || lower.starts_with("http://[::1]");
    let is_https = lower.starts_with("https://");
    match cap {
        Capability::Credentials | Capability::Notifications | Capability::Permissions => {
            is_https || is_loopback
        }
        Capability::FilePicker | Capability::Printing | Capability::DeepLinks => {
            is_https || lower.starts_with("http://") || lower.starts_with("file://")
        }
    }
}

#[derive(Debug, Default)]
pub struct PermissionBroker {
    grants: HashMap<(String, Capability), PermissionState>,
    audit: Vec<PermissionAuditEntry>,
}

impl PermissionBroker {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn state(&self, origin: &str, capability: Capability) -> PermissionState {
        if !is_origin_allowed_for(origin, capability) {
            return PermissionState::Denied;
        }
        self.grants
            .get(&(origin.to_owned(), capability))
            .copied()
            .unwrap_or(PermissionState::Prompt)
    }

    pub fn set_state(
        &mut self,
        origin: &str,
        capability: Capability,
        state: PermissionState,
    ) -> bool {
        if !is_origin_allowed_for(origin, capability) {
            return false;
        }
        self.grants.insert((origin.to_owned(), capability), state);
        self.record(origin, capability, state);
        true
    }

    pub fn request(
        &mut self,
        origin: &str,
        capability: Capability,
        prompt: impl FnOnce() -> PermissionDecision,
    ) -> PermissionState {
        if !is_origin_allowed_for(origin, capability) {
            self.record(origin, capability, PermissionState::Denied);
            return PermissionState::Denied;
        }
        let key = (origin.to_owned(), capability);
        if let Some(&existing) = self.grants.get(&key)
            && existing != PermissionState::Prompt
        {
            return existing;
        }
        let outcome = match prompt() {
            PermissionDecision::Allow => {
                self.grants.insert(key, PermissionState::Granted);
                PermissionState::Granted
            }
            PermissionDecision::Deny => {
                self.grants.insert(key, PermissionState::Denied);
                PermissionState::Denied
            }
            PermissionDecision::Dismiss => PermissionState::Prompt,
        };
        self.record(origin, capability, outcome);
        outcome
    }

    pub fn audit_log(&self) -> &[PermissionAuditEntry] {
        &self.audit
    }

    fn record(&mut self, origin: &str, capability: Capability, outcome: PermissionState) {
        self.audit.push(PermissionAuditEntry {
            origin: origin.to_owned(),
            capability,
            outcome,
        });
    }
}
