//! Binary framing for one persisted cache entry.
//!
//! `magic | key_len u32 | meta_len u32 | body_len u64 | checksum u64 | key | JSON meta | body`
//! (little endian). The checksum is FNV-1a over key, metadata and body, so truncation or
//! bit rot is rejected before anything is served.

use std::time::{Duration, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use super::DiskEntry;
use crate::http::Headers;
use crate::url::Url;

pub(super) const MAGIC: [u8; 8] = *b"MEGIDC01";
/// Magic + key/meta/body lengths + checksum.
pub(super) const HEADER_LEN: usize = 8 + 4 + 4 + 8 + 8;
pub(super) const MAX_KEY_BYTES: usize = 64 * 1024;
pub(super) const MAX_META_BYTES: usize = 1024 * 1024;
const FNV_OFFSET: u64 = 0xcbf2_9ce4_8422_2325;
const FNV_PRIME: u64 = 0x0000_0100_0000_01b3;

/// On-disk metadata (the body is framed separately, never JSON-encoded).
#[derive(Serialize, Deserialize)]
struct EntryMeta {
    key: String,
    status: u16,
    url: String,
    content_type: String,
    headers: Headers,
    stored_at_unix: u64,
    freshness_secs: u64,
    no_cache: bool,
    etag: Option<String>,
    last_modified: Option<String>,
    vary_user_agent: Option<String>,
    origin: Option<String>,
}

/// Stable hash used for entry file names.
pub(super) fn fnv1a(bytes: &[u8]) -> u64 {
    fnv1a_update(FNV_OFFSET, bytes)
}

fn fnv1a_update(mut hash: u64, bytes: &[u8]) -> u64 {
    for &byte in bytes {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(FNV_PRIME);
    }
    hash
}

/// Serializes one entry; `None` when metadata exceeds the format limits.
pub(super) fn encode(entry: &DiskEntry) -> Option<Vec<u8>> {
    let meta = EntryMeta {
        key: entry.key.clone(),
        status: entry.status,
        url: entry.url.as_str(),
        content_type: entry.content_type.clone(),
        headers: entry.headers.clone(),
        stored_at_unix: entry
            .stored_at
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs(),
        freshness_secs: entry.freshness.as_secs(),
        no_cache: entry.no_cache,
        etag: entry.etag.clone(),
        last_modified: entry.last_modified.clone(),
        vary_user_agent: entry.vary_user_agent.clone(),
        origin: entry.origin.clone(),
    };
    let meta = serde_json::to_vec(&meta).ok()?;
    let key = entry.key.as_bytes();
    if key.len() > MAX_KEY_BYTES || meta.len() > MAX_META_BYTES {
        return None;
    }
    let key_len = u32::try_from(key.len()).ok()?;
    let meta_len = u32::try_from(meta.len()).ok()?;
    let body_len = u64::try_from(entry.body.len()).ok()?;
    let checksum = fnv1a_update(fnv1a_update(fnv1a(key), &meta), &entry.body);
    let mut out = Vec::with_capacity(HEADER_LEN + key.len() + meta.len() + entry.body.len());
    out.extend_from_slice(&MAGIC);
    out.extend_from_slice(&key_len.to_le_bytes());
    out.extend_from_slice(&meta_len.to_le_bytes());
    out.extend_from_slice(&body_len.to_le_bytes());
    out.extend_from_slice(&checksum.to_le_bytes());
    out.extend_from_slice(key);
    out.extend_from_slice(&meta);
    out.extend_from_slice(&entry.body);
    Some(out)
}

/// Parses one entry file, rejecting truncation, corruption and key mismatches.
pub(super) fn decode(bytes: &[u8]) -> Option<DiskEntry> {
    if bytes.len() < HEADER_LEN || bytes[..8] != MAGIC {
        return None;
    }
    let key_len = usize::try_from(u32::from_le_bytes(bytes[8..12].try_into().ok()?)).ok()?;
    let meta_len = usize::try_from(u32::from_le_bytes(bytes[12..16].try_into().ok()?)).ok()?;
    let body_len = usize::try_from(u64::from_le_bytes(bytes[16..24].try_into().ok()?)).ok()?;
    let checksum = u64::from_le_bytes(bytes[24..32].try_into().ok()?);
    if key_len > MAX_KEY_BYTES || meta_len > MAX_META_BYTES {
        return None;
    }
    let total = HEADER_LEN
        .checked_add(key_len)?
        .checked_add(meta_len)?
        .checked_add(body_len)?;
    if total != bytes.len() {
        return None;
    }
    let key = &bytes[HEADER_LEN..HEADER_LEN + key_len];
    let meta = &bytes[HEADER_LEN + key_len..HEADER_LEN + key_len + meta_len];
    let body = &bytes[HEADER_LEN + key_len + meta_len..];
    if fnv1a_update(fnv1a_update(fnv1a(key), meta), body) != checksum {
        return None;
    }
    let key = std::str::from_utf8(key).ok()?;
    let meta: EntryMeta = serde_json::from_slice(meta).ok()?;
    if meta.key != key {
        return None;
    }
    Some(DiskEntry {
        key: meta.key,
        status: meta.status,
        url: Url::parse(&meta.url).ok()?,
        content_type: meta.content_type,
        headers: meta.headers,
        body: body.to_vec(),
        stored_at: UNIX_EPOCH.checked_add(Duration::from_secs(meta.stored_at_unix))?,
        freshness: Duration::from_secs(meta.freshness_secs),
        no_cache: meta.no_cache,
        etag: meta.etag,
        last_modified: meta.last_modified,
        vary_user_agent: meta.vary_user_agent,
        origin: meta.origin,
    })
}
