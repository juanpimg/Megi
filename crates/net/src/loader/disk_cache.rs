//! Opt-in persistent HTTP cache layer shared by [`super::ResourceLoader`]s.
//!
//! The in-memory cache stays the hot layer; this module persists the same RFC 9111
//! entries (URL key, status, response headers, body and validators) so a later process
//! or a fresh loader can reuse them instead of re-downloading.
//!
//! # Layout
//!
//! ```text
//! <root>/
//!   entries/
//!     <fnv1a-64(key)>.entry   one immutable file per cache entry
//!     .tmp-<pid>-<counter>    in-flight writes (never read as entries)
//! ```
//!
//! An entry file is `magic "MEGIDC01" | key_len u32 | meta_len u32 | body_len u64 |
//! fnv1a checksum u64 | key | JSON metadata | body` (little endian). The key is stored
//! inside the file and re-checked on every read, so a hash collision can never serve the
//! wrong URL. Metadata carries status, final URL, content type, response headers,
//! `stored_at` (wall clock), freshness lifetime, `no-cache`, validators, `Vary`/`Origin`
//! variant keys.
//!
//! # Concurrency and durability policy
//!
//! Multiple processes may share one directory:
//!
//! - **Writers** serialize into a uniquely named temp file in the same directory,
//!   `fsync` it and `rename` it over the target. Readers only ever observe a complete old
//!   or new file, never a partial one.
//! - **Readers** open and read by path. On POSIX an entry unlinked by another process
//!   stays readable through the open descriptor; a reader that loses the race gets
//!   `NotFound` and treats it as a cache miss.
//! - **Eviction** is advisory LRU by access time (file mtime is refreshed on hits). Each
//!   process keeps its own index, reconciled against the directory before evicting, so
//!   the byte budget is best-effort across processes: concurrent processes may briefly
//!   exceed it, never corrupt an entry. Deleting an open file may fail on Windows and is
//!   ignored.
//! - **Corruption** (bad magic, length mismatch, checksum mismatch, key mismatch) is
//!   treated as a miss and never served; the file is reclaimed by a later eviction.
//! - A crash between temp write and rename leaves a temp file that is ignored and
//!   removed after [`STALE_TEMP_AGE`]. Losing a rename on power failure only costs a
//!   cache miss; entry contents are fsynced before the rename publishes them.

use std::collections::HashMap;
use std::fs::{self, File, FileTimes, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use super::{CachedEntry, Resource};
use crate::http::Headers;
use crate::url::Url;

mod format;

use format::{decode, encode, fnv1a};

const ENTRY_SUFFIX: &str = ".entry";
const TEMP_PREFIX: &str = ".tmp-";
/// Temp files older than this belong to a crashed writer and are removed at open.
const STALE_TEMP_AGE: Duration = Duration::from_secs(60 * 60);

/// Opt-in on-disk HTTP cache layer.
///
/// Cheap to clone: clones share the same index and directory.
#[derive(Clone, Debug)]
pub struct DiskCache {
    inner: Arc<Inner>,
}

#[derive(Debug)]
struct Inner {
    root: PathBuf,
    entries_dir: PathBuf,
    max_bytes: u64,
    state: Mutex<State>,
    temp_counter: AtomicU64,
}

#[derive(Debug, Default)]
struct State {
    entries: HashMap<String, Indexed>,
    bytes: u64,
}

#[derive(Clone, Copy, Debug)]
struct Indexed {
    size: u64,
    last_used: SystemTime,
}

/// One RFC 9111 cache entry persisted on disk.
#[derive(Clone, Debug)]
pub(crate) struct DiskEntry {
    pub key: String,
    pub status: u16,
    pub url: Url,
    pub content_type: String,
    pub headers: Headers,
    pub body: Vec<u8>,
    pub stored_at: SystemTime,
    pub freshness: Duration,
    pub no_cache: bool,
    pub etag: Option<String>,
    pub last_modified: Option<String>,
    pub vary_user_agent: Option<String>,
    pub origin: Option<String>,
}

impl DiskCache {
    /// Opens (or creates) a disk cache rooted at `path` with a byte budget.
    ///
    /// The directory is scanned once; entries above `max_bytes` are evicted immediately.
    /// Entry bodies larger than `max_bytes` are never stored.
    pub fn new(path: impl AsRef<Path>, max_bytes: u64) -> io::Result<Self> {
        let root = path.as_ref().to_path_buf();
        let entries_dir = root.join("entries");
        fs::create_dir_all(&entries_dir)?;
        let state = scan_entries(&entries_dir)?;
        let cache = Self {
            inner: Arc::new(Inner {
                root,
                entries_dir,
                max_bytes,
                state: Mutex::new(state),
                temp_counter: AtomicU64::new(0),
            }),
        };
        {
            let mut state = cache.lock();
            cache.evict(&mut state);
        }
        Ok(cache)
    }

    /// Directory backing this cache.
    pub fn root(&self) -> &Path {
        &self.inner.root
    }

    /// Configured byte budget.
    pub fn max_bytes(&self) -> u64 {
        self.inner.max_bytes
    }

    /// Number of indexed entries.
    pub fn len(&self) -> usize {
        self.lock().entries.len()
    }

    /// Returns `true` when no entries are indexed.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Bytes currently accounted for.
    pub fn bytes(&self) -> u64 {
        self.lock().bytes
    }

    /// Removes every entry file (entry files and in-flight temp files).
    pub fn clear(&self) {
        let mut state = self.lock();
        state.entries.clear();
        state.bytes = 0;
        if let Ok(dir) = fs::read_dir(&self.inner.entries_dir) {
            for item in dir.flatten() {
                let _ = fs::remove_file(item.path());
            }
        }
    }

    /// Reads one entry, verifying its key, lengths and checksum.
    pub(crate) fn get(&self, key: &str) -> Option<DiskEntry> {
        let name = entry_file_name(key);
        if !self.lock().entries.contains_key(&name) {
            return None;
        }
        let path = self.inner.entries_dir.join(&name);
        let entry = read_entry(&path)?;
        if entry.key != key {
            return None;
        }
        let now = SystemTime::now();
        if let Some(indexed) = self.lock().entries.get_mut(&name) {
            indexed.last_used = now;
        }
        touch(&path, now);
        Some(entry)
    }

    /// Atomically stores (or replaces) one entry and evicts until within budget.
    pub(crate) fn put(&self, entry: &DiskEntry) {
        let Some(data) = encode(entry) else {
            return;
        };
        let size = data.len() as u64;
        if size > self.inner.max_bytes {
            self.remove(&entry.key);
            return;
        }
        let name = entry_file_name(&entry.key);
        if self.write_atomic(&name, &data).is_err() {
            return;
        }
        let mut state = self.lock();
        if let Some(previous) = state.entries.insert(
            name,
            Indexed {
                size,
                last_used: SystemTime::now(),
            },
        ) {
            state.bytes = state.bytes.saturating_sub(previous.size);
        }
        state.bytes = state.bytes.saturating_add(size);
        self.evict(&mut state);
    }

    /// Removes the entry for `key` (never a colliding entry of another URL).
    pub(crate) fn remove(&self, key: &str) {
        let name = entry_file_name(key);
        let path = self.inner.entries_dir.join(&name);
        if let Some(stored) = read_entry(&path)
            && stored.key != key
        {
            return;
        }
        let mut state = self.lock();
        if let Some(indexed) = state.entries.remove(&name) {
            state.bytes = state.bytes.saturating_sub(indexed.size);
        }
        drop(state);
        let _ = fs::remove_file(path);
    }

    /// Returns `true` when an entry file for `key` is indexed.
    pub(crate) fn contains(&self, key: &str) -> bool {
        self.lock().entries.contains_key(&entry_file_name(key))
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.inner
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Writes `data` to a unique temp file, fsyncs it and renames it over the target.
    fn write_atomic(&self, name: &str, data: &[u8]) -> io::Result<()> {
        let target = self.inner.entries_dir.join(name);
        let mut last_error = None;
        for _ in 0..8 {
            let counter = self.inner.temp_counter.fetch_add(1, Ordering::Relaxed);
            let temp = self
                .inner
                .entries_dir
                .join(format!("{TEMP_PREFIX}{}-{counter}", std::process::id()));
            match OpenOptions::new().write(true).create_new(true).open(&temp) {
                Ok(mut file) => {
                    let result = file.write_all(data).and_then(|()| file.sync_all());
                    drop(file);
                    let result = result.and_then(|()| fs::rename(&temp, &target));
                    if result.is_err() {
                        let _ = fs::remove_file(&temp);
                    }
                    return result;
                }
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
                    last_error = Some(error);
                }
                Err(error) => return Err(error),
            }
        }
        Err(last_error.unwrap_or_else(|| io::Error::other("could not create a temp cache file")))
    }

    /// Reconciles the index with the directory, then removes LRU entries over budget.
    fn evict(&self, state: &mut State) {
        reconcile(&self.inner.entries_dir, state);
        while state.bytes > self.inner.max_bytes {
            let Some(name) = state
                .entries
                .iter()
                .min_by_key(|(_, indexed)| indexed.last_used)
                .map(|(name, _)| name.clone())
            else {
                break;
            };
            if let Some(indexed) = state.entries.remove(&name) {
                state.bytes = state.bytes.saturating_sub(indexed.size);
            }
            let _ = fs::remove_file(self.inner.entries_dir.join(name));
        }
    }
}

impl DiskEntry {
    /// Captures an in-memory entry plus its response headers for persistence.
    pub(super) fn from_cached(key: String, entry: &CachedEntry, headers: &Headers) -> Self {
        Self {
            key,
            status: entry.resource.status,
            url: entry.resource.url.clone(),
            content_type: entry.resource.content_type.clone(),
            headers: headers.clone(),
            body: entry.resource.bytes.clone(),
            stored_at: SystemTime::now(),
            freshness: entry.freshness,
            no_cache: entry.no_cache,
            etag: entry.etag.clone(),
            last_modified: entry.last_modified.clone(),
            vary_user_agent: entry.vary_user_agent.clone(),
            origin: entry.origin.clone(),
        }
    }

    /// Rebuilds an in-memory entry, keeping only the freshness left since `stored_at`.
    pub(super) fn into_cached(self) -> CachedEntry {
        let elapsed = SystemTime::now()
            .duration_since(self.stored_at)
            .unwrap_or(Duration::ZERO);
        let content_type = if self.content_type.is_empty() {
            self.headers
                .iter()
                .find(|(name, _)| name.eq_ignore_ascii_case("content-type"))
                .map(|(_, value)| value.split(';').next().unwrap_or("").trim().to_owned())
                .unwrap_or_default()
        } else {
            self.content_type
        };
        CachedEntry {
            resource: Arc::new(Resource {
                status: self.status,
                url: self.url,
                bytes: self.body,
                content_type,
            }),
            stored_at: Instant::now(),
            freshness: self.freshness.saturating_sub(elapsed),
            no_cache: self.no_cache,
            etag: self.etag,
            last_modified: self.last_modified,
            vary_user_agent: self.vary_user_agent,
            origin: self.origin,
        }
    }
}

/// Stable file name for a cache key (FNV-1a; the key itself is verified on read).
fn entry_file_name(key: &str) -> String {
    format!("{:016x}{ENTRY_SUFFIX}", fnv1a(key.as_bytes()))
}

fn read_entry(path: &Path) -> Option<DiskEntry> {
    decode(&fs::read(path).ok()?)
}

/// Refreshes the access time used as the LRU key (best effort).
fn touch(path: &Path, now: SystemTime) {
    if let Ok(file) = File::open(path) {
        let times = FileTimes::new().set_accessed(now).set_modified(now);
        let _ = file.set_times(times);
    }
}

/// Builds the initial index, dropping temp files left by crashed writers.
fn scan_entries(entries_dir: &Path) -> io::Result<State> {
    let mut state = State::default();
    for item in fs::read_dir(entries_dir)? {
        let Ok(item) = item else {
            continue;
        };
        // Another process may rename or evict a file between `read_dir` and `metadata`.
        let Ok(metadata) = item.metadata() else {
            continue;
        };
        if !metadata.is_file() {
            continue;
        }
        let name = item.file_name().to_string_lossy().into_owned();
        if name.ends_with(ENTRY_SUFFIX) {
            let size = metadata.len();
            let last_used = metadata.modified().unwrap_or(UNIX_EPOCH);
            state.bytes = state.bytes.saturating_add(size);
            state.entries.insert(name, Indexed { size, last_used });
        } else if name.starts_with(TEMP_PREFIX) {
            let stale = match metadata.modified() {
                Ok(modified) => modified.elapsed().unwrap_or_default() > STALE_TEMP_AGE,
                Err(_) => true,
            };
            if stale {
                let _ = fs::remove_file(item.path());
            }
        }
    }
    Ok(state)
}

/// Rebuilds the index from the directory, keeping in-memory access times for entries
/// that still exist (other processes may have added or removed files meanwhile).
fn reconcile(entries_dir: &Path, state: &mut State) {
    let Ok(dir) = fs::read_dir(entries_dir) else {
        return;
    };
    let mut seen = HashMap::new();
    for item in dir.flatten() {
        let Ok(metadata) = item.metadata() else {
            continue;
        };
        if !metadata.is_file() {
            continue;
        }
        let name = item.file_name().to_string_lossy().into_owned();
        if !name.ends_with(ENTRY_SUFFIX) {
            continue;
        }
        let size = metadata.len();
        let last_used = state.entries.get(&name).map_or_else(
            || metadata.modified().unwrap_or(UNIX_EPOCH),
            |indexed| indexed.last_used,
        );
        seen.insert(name, Indexed { size, last_used });
    }
    state.entries = seen;
    state.bytes = state.entries.values().map(|indexed| indexed.size).sum();
}

#[cfg(test)]
mod tests;
