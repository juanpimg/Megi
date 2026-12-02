//! Manifest V3 (`manifest_version: 3`) parser and origin/permission matcher (M10#4).

use core::fmt;
use serde::Deserialize;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExtensionPermission {
    Storage,
    Tabs,
    Scripting,
    ActiveTab,
    Cookies,
}

impl ExtensionPermission {
    fn parse(raw: &str) -> Option<Self> {
        match raw.trim() {
            "storage" => Some(Self::Storage),
            "tabs" => Some(Self::Tabs),
            "scripting" => Some(Self::Scripting),
            "activeTab" => Some(Self::ActiveTab),
            "cookies" => Some(Self::Cookies),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ExtensionError {
    InvalidManifest(String),
    AlreadyInstalled(String),
    UnknownExtension(String),
    PermissionDenied { ext_id: String, detail: String },
}

impl fmt::Display for ExtensionError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidManifest(msg) => write!(f, "invalid MV3 manifest: {msg}"),
            Self::AlreadyInstalled(id) => write!(f, "extension already installed: {id}"),
            Self::UnknownExtension(id) => write!(f, "unknown extension: {id}"),
            Self::PermissionDenied { ext_id, detail } => {
                write!(f, "permission denied for {ext_id}: {detail}")
            }
        }
    }
}

impl std::error::Error for ExtensionError {}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ContentScriptRule {
    matches: Vec<String>,
    js: Vec<String>,
}

impl ContentScriptRule {
    #[must_use]
    pub fn matches_url(&self, url: &str) -> bool {
        self.matches.iter().any(|pat| match_pattern(pat, url))
    }

    #[must_use]
    pub fn scripts(&self) -> &[String] {
        &self.js
    }
}

#[derive(Deserialize)]
struct RawContentScript {
    #[serde(default)]
    matches: Vec<String>,
    #[serde(default)]
    js: Vec<String>,
}

#[derive(Deserialize)]
struct RawManifest {
    manifest_version: u32,
    name: String,
    version: String,
    #[serde(default)]
    permissions: Vec<String>,
    #[serde(default)]
    host_permissions: Vec<String>,
    #[serde(default)]
    content_scripts: Vec<RawContentScript>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExtensionManifest {
    id: String,
    name: String,
    version: String,
    permissions: Vec<ExtensionPermission>,
    host_permissions: Vec<String>,
    content_scripts: Vec<ContentScriptRule>,
}

impl ExtensionManifest {
    /// Validates and constructs an MV3 [`ExtensionManifest`] from JSON.
    pub fn parse_json(id: &str, json: &str) -> Result<Self, ExtensionError> {
        if id.trim().is_empty() {
            return Err(ExtensionError::InvalidManifest(
                "empty extension id".to_owned(),
            ));
        }
        let raw: RawManifest = serde_json::from_str(json)
            .map_err(|e| ExtensionError::InvalidManifest(e.to_string()))?;
        if raw.manifest_version != 3 {
            return Err(ExtensionError::InvalidManifest(format!(
                "unsupported manifest_version {}, expected 3",
                raw.manifest_version
            )));
        }
        if raw.name.trim().is_empty() || raw.version.trim().is_empty() {
            return Err(ExtensionError::InvalidManifest(
                "name and version are required".to_owned(),
            ));
        }

        let mut permissions = Vec::with_capacity(raw.permissions.len());
        for p in &raw.permissions {
            let perm = ExtensionPermission::parse(p).ok_or_else(|| {
                ExtensionError::InvalidManifest(format!("unknown permission: {p}"))
            })?;
            if !permissions.contains(&perm) {
                permissions.push(perm);
            }
        }

        for pat in &raw.host_permissions {
            validate_host_pattern(pat)?;
        }

        let mut content_scripts = Vec::with_capacity(raw.content_scripts.len());
        for cs in raw.content_scripts {
            for pat in &cs.matches {
                validate_host_pattern(pat)?;
            }
            content_scripts.push(ContentScriptRule {
                matches: cs.matches,
                js: cs.js,
            });
        }

        Ok(Self {
            id: id.to_owned(),
            name: raw.name,
            version: raw.version,
            permissions,
            host_permissions: raw.host_permissions,
            content_scripts,
        })
    }

    #[must_use]
    pub fn id(&self) -> &str {
        &self.id
    }

    #[must_use]
    pub fn name(&self) -> &str {
        &self.name
    }

    #[must_use]
    pub fn version(&self) -> &str {
        &self.version
    }

    #[must_use]
    pub fn has_permission(&self, perm: ExtensionPermission) -> bool {
        self.permissions.contains(&perm)
    }

    #[must_use]
    pub fn allows_host(&self, url: &str) -> bool {
        self.host_permissions
            .iter()
            .any(|pat| match_pattern(pat, url))
    }

    #[must_use]
    pub fn matching_scripts(&self, url: &str) -> Vec<String> {
        let mut out = Vec::new();
        for rule in &self.content_scripts {
            if rule.matches_url(url) {
                out.extend(rule.scripts().iter().cloned());
            }
        }
        out
    }
}

fn validate_host_pattern(pat: &str) -> Result<(), ExtensionError> {
    let trimmed = pat.trim();
    if trimmed == "<all_urls>" {
        return Ok(());
    }
    if !(trimmed.starts_with("https://") || trimmed.starts_with("http://")) {
        return Err(ExtensionError::InvalidManifest(format!(
            "disallowed origin pattern: {trimmed}"
        )));
    }
    Ok(())
}

fn match_pattern(pattern: &str, url: &str) -> bool {
    let pat = pattern.trim();
    if pat == "<all_urls>" {
        return url.starts_with("https://") || url.starts_with("http://");
    }
    if let Some(prefix) = pat.strip_suffix("/*") {
        return url == prefix || url.starts_with(&format!("{prefix}/"));
    }
    url == pat
}
