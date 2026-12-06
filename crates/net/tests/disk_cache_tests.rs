//! Persistent disk-cache tests for [`megi_net::ResourceLoader`].
//!
//! Offline by construction: a one-shot plain-HTTP server on `127.0.0.1:0`, a temporary
//! cache directory removed on drop. No sleeps (socket timeouts are the only safety net).

use std::io::{Read, Write};
use std::net::{Shutdown, TcpListener};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::thread::JoinHandle;
use std::time::Duration;

use megi_net::{DiskCache, FetchOptions, ResourceLoader, Url};

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new() -> Self {
        static COUNTER: AtomicU64 = AtomicU64::new(0);
        let unique = COUNTER.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "megi-net-disk-cache-{}-{unique}",
            std::process::id()
        ));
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

fn short_options() -> FetchOptions {
    FetchOptions {
        connect_timeout: Duration::from_secs(2),
        read_timeout: Duration::from_secs(2),
        ..FetchOptions::default()
    }
}

/// One-shot HTTP server: writes `responses[i]` on connection `i`, captures every request.
fn spawn_server(responses: Vec<Vec<u8>>) -> (String, JoinHandle<Vec<Vec<u8>>>) {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind loopback listener");
    let address = listener.local_addr().expect("listener address");
    let handle = std::thread::spawn(move || {
        let mut requests = Vec::new();
        for response in responses {
            let Ok((mut stream, _)) = listener.accept() else {
                break;
            };
            let mut request = Vec::new();
            let mut buffer = [0u8; 1024];
            loop {
                match stream.read(&mut buffer) {
                    Ok(0) => break,
                    Ok(read) => {
                        request.extend_from_slice(&buffer[..read]);
                        if request.windows(4).any(|window| window == b"\r\n\r\n") {
                            break;
                        }
                    }
                    Err(_) => break,
                }
            }
            requests.push(request);
            let _ = stream.write_all(&response);
            let _ = stream.flush();
            let _ = stream.shutdown(Shutdown::Write);
        }
        requests
    });
    (format!("http://{address}"), handle)
}

fn response(status: &str, headers: &[(&str, &str)], body: &[u8]) -> Vec<u8> {
    let mut head = format!("HTTP/1.1 {status}\r\n");
    for (name, value) in headers {
        head.push_str(name);
        head.push_str(": ");
        head.push_str(value);
        head.push_str("\r\n");
    }
    head.push_str(&format!("Content-Length: {}\r\n\r\n", body.len()));
    let mut bytes = head.into_bytes();
    bytes.extend_from_slice(body);
    bytes
}

fn url_for(base: &str, path: &str) -> Url {
    Url::parse(base)
        .expect("base URL")
        .join(path)
        .expect("join")
}

fn loader_with_disk(dir: &Path) -> ResourceLoader {
    let disk = DiskCache::new(dir.join("cache"), 8 * 1024 * 1024).expect("disk cache");
    ResourceLoader::with_options(short_options()).with_disk_cache(disk)
}

fn entry_files(dir: &Path) -> Vec<PathBuf> {
    let mut files: Vec<PathBuf> = std::fs::read_dir(dir.join("cache").join("entries"))
        .expect("entries dir")
        .flatten()
        .map(|item| item.path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "entry"))
        .collect();
    files.sort();
    files
}

#[test]
fn fresh_disk_entry_serves_a_second_loader_without_network() {
    let dir = TempDir::new();
    let (base, server) = spawn_server(vec![response(
        "200 OK",
        &[
            ("Content-Type", "text/plain"),
            ("Cache-Control", "max-age=3600"),
        ],
        b"persisted body",
    )]);
    let url = url_for(&base, "/asset.txt");

    {
        let mut loader = loader_with_disk(&dir.path);
        let first = loader.load(&url).expect("first load");
        assert_eq!(first.bytes, b"persisted body");
        assert_eq!(loader.cache_misses(), 1);
    }
    server.join().expect("server thread");

    // The server is gone: only the disk entry can satisfy this load.
    let mut loader = loader_with_disk(&dir.path);
    let second = loader
        .load(&url)
        .expect("disk hit after the server is gone");
    assert_eq!(second.bytes, b"persisted body");
    assert_eq!(loader.cache_hits(), 1);
    assert_eq!(loader.cache_misses(), 0);
}

#[test]
fn stale_disk_entry_is_revalidated_with_conditional_headers() {
    let dir = TempDir::new();
    let (base, server) = spawn_server(vec![
        response(
            "200 OK",
            &[
                ("Content-Type", "text/plain"),
                ("Cache-Control", "max-age=0"),
                ("ETag", "\"abc\""),
            ],
            b"validated body",
        ),
        response(
            "304 Not Modified",
            &[("ETag", "\"abc\""), ("Cache-Control", "max-age=60")],
            b"",
        ),
    ]);
    let url = url_for(&base, "/stale.txt");

    {
        let mut loader = loader_with_disk(&dir.path);
        let first = loader.load(&url).expect("first load");
        assert_eq!(first.bytes, b"validated body");
    }
    // A fresh loader (empty memory cache) must find the stale disk entry, send
    // `If-None-Match` and serve the stored body on `304`.
    let mut loader = loader_with_disk(&dir.path);
    let second = loader.load(&url).expect("revalidated load");
    assert_eq!(second.bytes, b"validated body");
    assert_eq!(loader.cache_revalidations(), 1);
    assert_eq!(loader.cache_hits(), 1);

    let requests = server.join().expect("server thread");
    assert_eq!(requests.len(), 2);
    let revalidation = String::from_utf8_lossy(&requests[1]).to_ascii_lowercase();
    assert!(
        revalidation.contains("if-none-match: \"abc\""),
        "the disk entry's validator must be sent: {revalidation}"
    );
}

#[test]
fn corrupted_entry_file_is_ignored_and_refetched() {
    let dir = TempDir::new();
    let (base, server) = spawn_server(vec![
        response(
            "200 OK",
            &[
                ("Content-Type", "text/plain"),
                ("Cache-Control", "max-age=3600"),
            ],
            b"first body",
        ),
        response(
            "200 OK",
            &[
                ("Content-Type", "text/plain"),
                ("Cache-Control", "max-age=3600"),
            ],
            b"second body",
        ),
    ]);
    let url = url_for(&base, "/corrupt.txt");

    {
        let mut loader = loader_with_disk(&dir.path);
        loader.load(&url).expect("first load");
    }
    let entries = entry_files(&dir.path);
    assert_eq!(entries.len(), 1, "one persisted entry");
    let mut bytes = std::fs::read(&entries[0]).expect("read entry");
    bytes.truncate(bytes.len() / 2);
    std::fs::write(&entries[0], &bytes).expect("corrupt entry");

    let mut loader = loader_with_disk(&dir.path);
    let second = loader
        .load(&url)
        .expect("corrupted entry must not be served");
    assert_eq!(second.bytes, b"second body");
    assert_eq!(loader.cache_misses(), 1);
    server.join().expect("server thread");
}
