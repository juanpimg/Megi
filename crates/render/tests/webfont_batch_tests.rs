//! Bounded-parallel `@font-face` fetching (`crates/render/src/webfonts_fetch.rs`).
//!
//! The faces of one page are independent transfers (CSS Fonts 4 §4.1 `src` lists
//! one resource per candidate), but the registry must stay independent of the
//! order in which those transfers complete: the tests below pin both halves —
//! one bounded wave per batch instead of one request per face, and the
//! declaration order of the warnings that the failures produce.

use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use megi_css::FontFaceRule;
use megi_net::{ResourceLoader, Url};

/// Latency injected into every font response: without it there is nothing to measure.
const LATENCY: Duration = Duration::from_millis(120);

/// Size of the padded DejaVu face used by the byte-cap test (above the old 8 MiB cap).
const PADDED_FACE_BYTES: usize = 9_600_000;

fn fixture(name: &str) -> Vec<u8> {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures/render")
        .join(name);
    std::fs::read(&path).unwrap_or_else(|error| panic!("read {}: {error}", path.display()))
}

/// A `@font-face` whose single `src` is `/f{index}.woff2` on the test server.
fn face(index: usize, port: u16) -> (Url, FontFaceRule) {
    let source = format!("http://127.0.0.1:{port}/f{index}.woff2");
    let url = Url::parse(&source).expect("font url");
    let rule = FontFaceRule {
        family: format!("Slow {index}"),
        sources: vec![(source, String::new())],
        weight: "400".to_owned(),
        style: "normal".to_owned(),
        unicode_ranges: Vec::new(),
    };
    (url, rule)
}

/// Local HTTP server that answers `/fN.woff2` with `bodies[N]` after [`LATENCY`]
/// and records the peak number of responses in flight at the same time.
struct LatencyServer {
    port: u16,
    peak: Arc<AtomicUsize>,
    stop: Arc<AtomicBool>,
    handle: Option<std::thread::JoinHandle<()>>,
}

impl LatencyServer {
    fn start(bodies: HashMap<String, Vec<u8>>) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
        let port = listener.local_addr().expect("addr").port();
        listener.set_nonblocking(true).expect("nonblocking");
        let peak = Arc::new(AtomicUsize::new(0));
        let stop = Arc::new(AtomicBool::new(false));
        let bodies = Arc::new(bodies);
        let (thread_peak, thread_stop) = (Arc::clone(&peak), Arc::clone(&stop));
        let handle = std::thread::spawn(move || {
            let in_flight = Arc::new(AtomicUsize::new(0));
            let mut workers = Vec::new();
            while !thread_stop.load(Ordering::SeqCst) {
                match listener.accept() {
                    Ok((stream, _)) => {
                        let (bodies, in_flight, peak) = (
                            Arc::clone(&bodies),
                            Arc::clone(&in_flight),
                            Arc::clone(&thread_peak),
                        );
                        workers.push(std::thread::spawn(move || {
                            answer(stream, &bodies, &in_flight, &peak);
                        }));
                    }
                    Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                        std::thread::sleep(Duration::from_millis(2));
                    }
                    Err(error) => panic!("accept: {error}"),
                }
            }
            for worker in workers {
                worker.join().expect("worker thread");
            }
        });
        Self {
            port,
            peak,
            stop,
            handle: Some(handle),
        }
    }

    /// Peak number of font responses that were in flight at the same time.
    fn peak(&self) -> usize {
        self.peak.load(Ordering::SeqCst)
    }
}

impl Drop for LatencyServer {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(handle) = self.handle.take() {
            handle.join().expect("server thread");
        }
    }
}

fn answer(
    mut stream: TcpStream,
    bodies: &HashMap<String, Vec<u8>>,
    in_flight: &AtomicUsize,
    peak: &AtomicUsize,
) {
    let mut request = [0u8; 4096];
    let read = stream.read(&mut request).unwrap_or(0);
    let head = String::from_utf8_lossy(&request[..read]).to_string();
    let path = head.split_whitespace().nth(1).unwrap_or("/").to_owned();
    let current = in_flight.fetch_add(1, Ordering::SeqCst) + 1;
    peak.fetch_max(current, Ordering::SeqCst);
    std::thread::sleep(LATENCY);
    let (status, body): (&str, &[u8]) = match bodies.get(&path) {
        Some(body) => ("200 OK", body),
        None => ("404 Not Found", b"not found"),
    };
    let response = format!(
        "HTTP/1.1 {status}\r\nContent-Type: font/woff2\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    );
    let _ = stream.write_all(response.as_bytes());
    let _ = stream.write_all(body);
    in_flight.fetch_sub(1, Ordering::SeqCst);
}

/// One WOFF2 body per face, keyed by the request path the face points at.
fn bodies(count: usize, body: &[u8]) -> HashMap<String, Vec<u8>> {
    (0..count)
        .map(|index| (format!("/f{index}.woff2"), body.to_vec()))
        .collect()
}

#[test]
fn eight_faces_load_in_one_bounded_wave() {
    const FACES: usize = 8;
    let server = LatencyServer::start(bodies(FACES, &fixture("OpenSans-Regular-latin.woff2")));
    let faces: Vec<(Url, FontFaceRule)> = (0..FACES).map(|i| face(i, server.port)).collect();
    let mut loader = ResourceLoader::new();
    let mut warnings = Vec::new();

    let started = Instant::now();
    let loaded = megi_render::webfonts::load_webfonts(&faces, &mut loader, false, &mut warnings);
    let elapsed = started.elapsed();

    assert_eq!(loaded.loaded, FACES, "warnings: {warnings:?}");
    assert_eq!(loaded.failed, 0, "warnings: {warnings:?}");
    // Four concurrent transfers is the floor of a real wave; asking for eight keeps
    // the assertion robust when the runtime schedules fewer workers.
    assert!(
        server.peak() >= 4,
        "expected a bounded parallel wave, peak in flight was {} after {elapsed:?}",
        server.peak()
    );
    // Serial fetching costs FACES * LATENCY; a wave costs LATENCY plus overhead.
    assert!(
        elapsed < LATENCY * (FACES as u32 / 2),
        "expected fewer than half the serial latency, took {elapsed:?}"
    );
}

#[test]
fn the_wave_stays_within_the_net_batch_concurrency() {
    const FACES: usize = 20;
    let server = LatencyServer::start(bodies(FACES, &fixture("OpenSans-Regular-latin.woff2")));
    let faces: Vec<(Url, FontFaceRule)> = (0..FACES).map(|i| face(i, server.port)).collect();
    let mut loader = ResourceLoader::new();
    let mut warnings = Vec::new();

    let loaded = megi_render::webfonts::load_webfonts(&faces, &mut loader, false, &mut warnings);

    assert_eq!(loaded.loaded, FACES, "warnings: {warnings:?}");
    // `megi-net` owns the bound: the render stage must not invent a wider pool.
    assert!(
        server.peak() <= megi_net::MAX_BATCH_CONCURRENCY,
        "peak in flight {} exceeds MAX_BATCH_CONCURRENCY",
        server.peak()
    );
}

#[test]
fn failed_faces_warn_in_declaration_order() {
    const FACES: usize = 6;
    // Faces 2 and 5 have no body on the server: they answer 404 out of order,
    // because a 404 listener replies as soon as its latency elapses while the
    // successful ones also have to write the payload.
    let mut served = bodies(FACES, &fixture("OpenSans-Regular-latin.woff2"));
    served.remove("/f2.woff2");
    served.remove("/f5.woff2");
    let server = LatencyServer::start(served);
    let faces: Vec<(Url, FontFaceRule)> = (0..FACES).map(|i| face(i, server.port)).collect();
    let mut loader = ResourceLoader::new();
    let mut warnings = Vec::new();

    let loaded = megi_render::webfonts::load_webfonts(&faces, &mut loader, false, &mut warnings);

    assert_eq!(loaded.loaded, FACES - 2, "warnings: {warnings:?}");
    assert_eq!(loaded.failed, 2, "warnings: {warnings:?}");
    let reported: Vec<&str> = warnings
        .iter()
        .filter_map(|warning| warning.split('"').nth(1))
        .collect();
    assert_eq!(
        reported,
        vec!["Slow 2", "Slow 5"],
        "warnings must be reported in @font-face declaration order: {warnings:?}"
    );
}

#[test]
fn a_face_above_the_old_eight_mib_cap_still_loads() {
    // https://www.iana.org serves NotoSans-Japanese as an uncompressed 9_586_480-byte
    // TTF: admitting it costs its own size in the font database, which is capped at
    // 64 MiB (megi_fonts), so an 8 MiB per-file cap discards a face the database
    // could hold. A padded sfnt exercises the same path without the network.
    let mut sfnt = std::fs::read(
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../fonts/assets/DejaVuSans.ttf"),
    )
    .expect("bundled TTF");
    sfnt.resize(PADDED_FACE_BYTES, 0);
    let server = LatencyServer::start(HashMap::from([("/f0.woff2".to_owned(), sfnt)]));
    let faces = vec![face(0, server.port)];
    let mut loader = ResourceLoader::new();
    let mut warnings = Vec::new();

    let loaded = megi_render::webfonts::load_webfonts(&faces, &mut loader, false, &mut warnings);

    assert_eq!(loaded.loaded, 1, "warnings: {warnings:?}");
    assert_eq!(loaded.failed, 0, "warnings: {warnings:?}");
    assert_eq!(loaded.bytes, PADDED_FACE_BYTES);
}

#[test]
fn a_wave_never_registers_beyond_the_page_byte_budget() {
    // Three faces that each fit the per-source cap and the whole page budget on
    // their own, but not together. A wave fetches them in one batch, so the page
    // budget has to be enforced on what is registered, not only on the snapshot
    // of remaining bytes taken when the wave was launched.
    const FACE_BYTES: usize = 1_200_000;
    const PAGE_BUDGET: usize = 2_000_000;
    let mut sfnt = std::fs::read(
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../fonts/assets/DejaVuSans.ttf"),
    )
    .expect("bundled TTF");
    sfnt.resize(FACE_BYTES, 0);
    let server = LatencyServer::start(bodies(3, &sfnt));
    let faces: Vec<(Url, FontFaceRule)> = (0..3).map(|i| face(i, server.port)).collect();
    let mut loader = ResourceLoader::new();
    let mut warnings = Vec::new();

    let loaded = megi_render::webfonts::load_webfonts_with_limits(
        &faces,
        &mut loader,
        false,
        megi_render::webfonts::WebFontLimits {
            max_web_fonts: 8,
            max_web_font_bytes: FACE_BYTES + 1,
            max_total_web_font_bytes: PAGE_BUDGET,
        },
        &mut warnings,
    );

    assert!(
        loaded.bytes <= PAGE_BUDGET,
        "registered {} bytes with a {} byte page budget: {warnings:?}",
        loaded.bytes,
        PAGE_BUDGET
    );
    assert_eq!(loaded.loaded, 1, "warnings: {warnings:?}");
    assert_eq!(loaded.failed, 2, "warnings: {warnings:?}");
    assert!(
        warnings
            .iter()
            .filter(|warning| warning.contains("exceeds the total budget"))
            .count()
            >= 2,
        "every face over the page budget must warn: {warnings:?}"
    );
}

#[test]
fn forty_five_faces_do_not_pay_forty_five_serial_ttfbs() {
    // Same shape as www.rust-lang.org / blog.rust-lang.org: 45 faces, ~190 ms TTFB.
    // The wave schedule must turn 45 serial waits into ~4 waves; the exact wall time
    // depends on the host, so the assertion is half of the serial lower bound.
    const FACES: usize = 45;
    let server = LatencyServer::start(bodies(FACES, &fixture("OpenSans-Regular-latin.woff2")));
    let faces: Vec<(Url, FontFaceRule)> = (0..FACES).map(|i| face(i, server.port)).collect();
    let mut loader = ResourceLoader::new();
    let mut warnings = Vec::new();

    let started = Instant::now();
    let loaded = megi_render::webfonts::load_webfonts(&faces, &mut loader, false, &mut warnings);
    let elapsed = started.elapsed();

    assert_eq!(loaded.loaded, FACES, "warnings: {warnings:?}");
    assert_eq!(loaded.failed, 0, "warnings: {warnings:?}");
    assert!(
        server.peak() >= 4 && server.peak() <= megi_net::MAX_BATCH_CONCURRENCY,
        "one bounded wave schedule, peak in flight {}",
        server.peak()
    );
    assert!(
        elapsed < LATENCY * (FACES as u32 / 2),
        "45 serial TTFBs would take {:?}; the wave took {elapsed:?}",
        LATENCY * FACES as u32
    );
}
