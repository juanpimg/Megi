//! Syncable browser profile (bookmarks, preferences, installed extensions) with LWW merge (M10#4).

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use super::crypto::{EncryptedSyncEnvelope, SyncError};

/// Timestamped sync record supporting tombstones and commutative LWW merge.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SyncEntry {
    value: String,
    updated_at: u64,
    deleted: bool,
}

impl SyncEntry {
    fn newer_than(&self, other: &Self) -> bool {
        (self.updated_at, self.deleted, &self.value)
            > (other.updated_at, other.deleted, &other.value)
    }

    fn active_value(&self) -> Option<&str> {
        (!self.deleted).then_some(self.value.as_str())
    }
}

/// Encrypted-at-rest user profile snapshot synchronized across devices.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SyncProfile {
    account_id: String,
    bookmarks: BTreeMap<String, SyncEntry>,
    preferences: BTreeMap<String, SyncEntry>,
    installed_extensions: BTreeMap<String, SyncEntry>,
}

impl SyncProfile {
    #[must_use]
    pub fn new(account_id: impl Into<String>) -> Self {
        Self {
            account_id: account_id.into(),
            bookmarks: BTreeMap::new(),
            preferences: BTreeMap::new(),
            installed_extensions: BTreeMap::new(),
        }
    }

    pub fn upsert_bookmark(&mut self, id: &str, url: &str, updated_at: u64) {
        insert_lww(
            &mut self.bookmarks,
            id,
            SyncEntry {
                value: url.to_owned(),
                updated_at,
                deleted: false,
            },
        );
    }

    pub fn remove_bookmark(&mut self, id: &str, updated_at: u64) {
        insert_lww(
            &mut self.bookmarks,
            id,
            SyncEntry {
                value: String::new(),
                updated_at,
                deleted: true,
            },
        );
    }

    pub fn set_preference(&mut self, key: &str, value: &str, updated_at: u64) {
        insert_lww(
            &mut self.preferences,
            key,
            SyncEntry {
                value: value.to_owned(),
                updated_at,
                deleted: false,
            },
        );
    }

    pub fn set_extension(&mut self, ext_id: &str, version: &str, updated_at: u64) {
        insert_lww(
            &mut self.installed_extensions,
            ext_id,
            SyncEntry {
                value: version.to_owned(),
                updated_at,
                deleted: false,
            },
        );
    }

    #[must_use]
    pub fn bookmark(&self, id: &str) -> Option<&str> {
        self.bookmarks.get(id).and_then(SyncEntry::active_value)
    }

    #[must_use]
    pub fn preference(&self, key: &str) -> Option<&str> {
        self.preferences.get(key).and_then(SyncEntry::active_value)
    }

    #[must_use]
    pub fn extension_version(&self, ext_id: &str) -> Option<&str> {
        self.installed_extensions
            .get(ext_id)
            .and_then(SyncEntry::active_value)
    }

    /// Merges `other` into `self` deterministically via last-writer-wins timestamps.
    pub fn merge(&mut self, other: &Self) {
        if self.account_id != other.account_id {
            return;
        }
        merge_map(&mut self.bookmarks, &other.bookmarks);
        merge_map(&mut self.preferences, &other.preferences);
        merge_map(&mut self.installed_extensions, &other.installed_extensions);
    }

    pub fn export_encrypted(
        &self,
        passphrase: &str,
        salt: [u8; 16],
        nonce: [u8; 16],
    ) -> Result<EncryptedSyncEnvelope, SyncError> {
        let json = serde_json::to_vec(self).map_err(|e| SyncError::Serialization(e.to_string()))?;
        Ok(EncryptedSyncEnvelope::seal_bytes(
            passphrase, salt, nonce, &json,
        ))
    }

    pub fn import_encrypted(
        passphrase: &str,
        envelope: &EncryptedSyncEnvelope,
    ) -> Result<Self, SyncError> {
        let plaintext = envelope.open_bytes(passphrase)?;
        serde_json::from_slice(&plaintext).map_err(|e| SyncError::Serialization(e.to_string()))
    }
}

fn insert_lww(map: &mut BTreeMap<String, SyncEntry>, key: &str, incoming: SyncEntry) {
    match map.get_mut(key) {
        Some(existing) => {
            if incoming.newer_than(existing) {
                *existing = incoming;
            }
        }
        None => {
            map.insert(key.to_owned(), incoming);
        }
    }
}

fn merge_map(dst: &mut BTreeMap<String, SyncEntry>, src: &BTreeMap<String, SyncEntry>) {
    for (k, entry) in src {
        insert_lww(dst, k, entry.clone());
    }
}
