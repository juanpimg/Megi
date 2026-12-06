use super::*;
use crate::url::Url;
use std::sync::atomic::{AtomicU64, Ordering};

static COUNTER: AtomicU64 = AtomicU64::new(0);

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new() -> Self {
        let unique = COUNTER.fetch_add(1, Ordering::Relaxed);
        let path =
            std::env::temp_dir().join(format!("megi-disk-cache-{}-{unique}", std::process::id()));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).expect("temp dir");
        Self { path }
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.path);
    }
}

fn entry(key: &str, body: &[u8]) -> DiskEntry {
    DiskEntry {
        key: key.to_owned(),
        status: 200,
        url: Url::parse("https://example.test/app.js").expect("url"),
        content_type: "text/javascript".to_owned(),
        headers: vec![("content-type".to_owned(), "text/javascript".to_owned())],
        body: body.to_vec(),
        stored_at: SystemTime::now(),
        freshness: Duration::from_secs(60),
        no_cache: false,
        etag: Some("\"v1\"".to_owned()),
        last_modified: None,
        vary_user_agent: None,
        origin: None,
    }
}

#[test]
fn entry_round_trips_through_a_fresh_instance() {
    let dir = TempDir::new();
    {
        let cache = DiskCache::new(&dir.path, 1 << 20).expect("open");
        cache.put(&entry("https://example.test/a.js", b"body-a"));
    }
    let cache = DiskCache::new(&dir.path, 1 << 20).expect("reopen");
    assert_eq!(cache.len(), 1);
    let stored = cache
        .get("https://example.test/a.js")
        .expect("entry after reopen");
    assert_eq!(stored.body, b"body-a");
    assert_eq!(stored.etag.as_deref(), Some("\"v1\""));
    assert_eq!(stored.status, 200);
    assert_eq!(stored.content_type, "text/javascript");
    assert_eq!(stored.url.as_str(), "https://example.test/app.js");
}

#[test]
fn eviction_removes_the_least_recently_used_entry() {
    let dir = TempDir::new();
    let cache = DiskCache::new(&dir.path, 1_000).expect("open");
    let a = entry("https://example.test/a", &[b'a'; 100]);
    let b = entry("https://example.test/b", &[b'b'; 100]);
    cache.put(&a);
    cache.put(&b);
    // Deterministic access order: `a` is older than `b`.
    {
        let mut state = cache.inner.state.lock().expect("state");
        let now = SystemTime::now();
        let name_a = entry_file_name(&a.key);
        let name_b = entry_file_name(&b.key);
        state.entries.get_mut(&name_a).expect("a indexed").last_used =
            now - Duration::from_secs(120);
        state.entries.get_mut(&name_b).expect("b indexed").last_used =
            now - Duration::from_secs(60);
    }
    cache.put(&entry("https://example.test/c", &[b'c'; 100]));
    assert!(cache.get("https://example.test/a").is_none(), "LRU evicted");
    assert!(cache.get("https://example.test/b").is_some());
    assert!(cache.get("https://example.test/c").is_some());
    assert!(cache.bytes() <= 1_000);
}

#[test]
fn corrupted_and_partial_files_are_ignored() {
    let dir = TempDir::new();
    let cache = DiskCache::new(&dir.path, 1 << 20).expect("open");
    cache.put(&entry("https://example.test/corrupt", b"payload"));
    let path = cache
        .inner
        .entries_dir
        .join(entry_file_name("https://example.test/corrupt"));
    let mut bytes = std::fs::read(&path).expect("read entry");
    bytes.truncate(bytes.len() - 2);
    std::fs::write(&path, &bytes).expect("truncate entry");
    assert!(cache.get("https://example.test/corrupt").is_none());
    // A stray temp file is never served.
    std::fs::write(cache.inner.entries_dir.join(".tmp-stray"), b"partial").expect("temp file");
    assert!(cache.get("https://example.test/other").is_none());
}

#[test]
fn concurrent_writers_only_publish_complete_entries() {
    let dir = TempDir::new();
    DiskCache::new(&dir.path, 1 << 20)
        .expect("open")
        .put(&entry("https://example.test/shared", &[7u8; 512]));
    let writers: Vec<_> = (0..4)
        .map(|id| {
            let path = dir.path.clone();
            std::thread::spawn(move || {
                let cache = DiskCache::new(&path, 1 << 20).expect("open");
                for iteration in 0..10 {
                    let body = vec![u8::try_from(id).expect("id fits"); 512 + iteration];
                    cache.put(&entry("https://example.test/shared", &body));
                }
            })
        })
        .collect();
    let reader = {
        let path = dir.path.clone();
        std::thread::spawn(move || {
            let cache = DiskCache::new(&path, 1 << 20).expect("open");
            for _ in 0..100 {
                if let Some(stored) = cache.get("https://example.test/shared") {
                    assert!(stored.body.len() >= 512, "torn body length");
                    assert!(
                        stored.body.iter().all(|&byte| byte == stored.body[0]),
                        "torn body content"
                    );
                }
            }
        })
    };
    for writer in writers {
        writer.join().expect("writer");
    }
    reader.join().expect("reader");
}

#[test]
fn oversized_entries_are_not_stored() {
    let dir = TempDir::new();
    let cache = DiskCache::new(&dir.path, 64).expect("open");
    cache.put(&entry("https://example.test/big", &[0u8; 1024]));
    assert!(cache.get("https://example.test/big").is_none());
    assert_eq!(cache.bytes(), 0);
}
