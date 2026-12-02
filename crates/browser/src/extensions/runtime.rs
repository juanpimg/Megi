//! Extension sandbox host enforcing origin consent, isolated storage, and audit trail (M10#4).

use std::collections::{BTreeMap, HashMap, HashSet};

use super::manifest::{ExtensionError, ExtensionManifest, ExtensionPermission};

struct LoadedExtension {
    manifest: ExtensionManifest,
    consented_origins: HashSet<String>,
    storage: BTreeMap<String, String>,
}

/// Privileged host managing installed MV3 extensions with per-extension storage and origin boundaries.
#[derive(Default)]
pub struct ExtensionHost {
    extensions: HashMap<String, LoadedExtension>,
    audit_log: Vec<String>,
}

impl ExtensionHost {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Validates and installs an extension from its MV3 manifest JSON.
    pub fn install(&mut self, id: &str, manifest_json: &str) -> Result<(), ExtensionError> {
        if self.extensions.contains_key(id) {
            return Err(ExtensionError::AlreadyInstalled(id.to_owned()));
        }
        let manifest = ExtensionManifest::parse_json(id, manifest_json)?;
        self.extensions.insert(
            id.to_owned(),
            LoadedExtension {
                manifest,
                consented_origins: HashSet::new(),
                storage: BTreeMap::new(),
            },
        );
        self.audit_log.push(format!("install:{id}"));
        Ok(())
    }

    /// Grants explicit user consent for extension `id` to run on `origin`.
    pub fn grant_origin_consent(&mut self, id: &str, origin: &str) {
        if let Some(ext) = self.extensions.get_mut(id) {
            ext.consented_origins
                .insert(origin.trim_end_matches('/').to_owned());
            self.audit_log.push(format!("grant:{id}:{origin}"));
        }
    }

    /// Resolves content scripts allowed to run for `id` on navigation target `url`.
    pub fn scripts_for_navigation(
        &mut self,
        id: &str,
        url: &str,
    ) -> Result<Vec<String>, ExtensionError> {
        let Some(ext) = self.extensions.get(id) else {
            return Err(ExtensionError::UnknownExtension(id.to_owned()));
        };
        if !ext.manifest.has_permission(ExtensionPermission::Scripting) {
            let detail = "missing scripting permission".to_owned();
            self.audit_log.push(format!("deny:{id}:{url}:{detail}"));
            return Err(ExtensionError::PermissionDenied {
                ext_id: id.to_owned(),
                detail,
            });
        }
        if !ext.manifest.allows_host(url) {
            let detail = format!("origin outside host_permissions: {url}");
            self.audit_log.push(format!("deny:{id}:{url}:{detail}"));
            return Err(ExtensionError::PermissionDenied {
                ext_id: id.to_owned(),
                detail,
            });
        }
        let origin = extract_origin(url);
        if !ext.consented_origins.contains(&origin) {
            let detail = format!("missing user consent for origin: {origin}");
            self.audit_log.push(format!("deny:{id}:{url}:{detail}"));
            return Err(ExtensionError::PermissionDenied {
                ext_id: id.to_owned(),
                detail,
            });
        }
        Ok(ext.manifest.matching_scripts(url))
    }

    /// Writes `key = value` inside extension `id`'s isolated storage namespace.
    pub fn set_storage(&mut self, id: &str, key: &str, value: &str) -> Result<(), ExtensionError> {
        let Some(ext) = self.extensions.get_mut(id) else {
            return Err(ExtensionError::UnknownExtension(id.to_owned()));
        };
        if !ext.manifest.has_permission(ExtensionPermission::Storage) {
            let detail = "missing storage permission".to_owned();
            self.audit_log.push(format!("deny:{id}:storage:{detail}"));
            return Err(ExtensionError::PermissionDenied {
                ext_id: id.to_owned(),
                detail,
            });
        }
        ext.storage.insert(key.to_owned(), value.to_owned());
        Ok(())
    }

    /// Reads `key` strictly from extension `id`'s isolated storage namespace.
    pub fn get_storage(&mut self, id: &str, key: &str) -> Result<Option<String>, ExtensionError> {
        let Some(ext) = self.extensions.get(id) else {
            return Err(ExtensionError::UnknownExtension(id.to_owned()));
        };
        if !ext.manifest.has_permission(ExtensionPermission::Storage) {
            let detail = "missing storage permission".to_owned();
            self.audit_log.push(format!("deny:{id}:storage:{detail}"));
            return Err(ExtensionError::PermissionDenied {
                ext_id: id.to_owned(),
                detail,
            });
        }
        Ok(ext.storage.get(key).cloned())
    }

    #[must_use]
    pub fn audit_log(&self) -> &[String] {
        &self.audit_log
    }
}

fn extract_origin(url: &str) -> String {
    let Some(scheme_end) = url.find("://") else {
        return url.to_owned();
    };
    let rest = &url[scheme_end + 3..];
    match rest.find('/') {
        Some(slash) => url[..scheme_end + 3 + slash].to_owned(),
        None => url.to_owned(),
    }
}
