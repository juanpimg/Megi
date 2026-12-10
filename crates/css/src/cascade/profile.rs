//! Optional cascade substage counters (`MEGI_TRACE_PHASES=1`).
//!
//! The counters are atomics so the parallel resolver can aggregate worker time.
//! `enabled()` is read once per element; the `Instant::now` calls only run when
//! tracing is on.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::Duration;

static ENABLED: AtomicBool = AtomicBool::new(false);
pub(crate) static INDEX_NS: AtomicU64 = AtomicU64::new(0);
pub(crate) static MATCH_NS: AtomicU64 = AtomicU64::new(0);
pub(crate) static CASCADE_NS: AtomicU64 = AtomicU64::new(0);
pub(crate) static COMPUTE_NS: AtomicU64 = AtomicU64::new(0);
pub(crate) static SHARING_NS: AtomicU64 = AtomicU64::new(0);
pub(crate) static PSEUDO_NS: AtomicU64 = AtomicU64::new(0);
static ELEMENTS: AtomicU64 = AtomicU64::new(0);
static CANDIDATES: AtomicU64 = AtomicU64::new(0);
static MATCHED: AtomicU64 = AtomicU64::new(0);

#[inline]
pub(crate) fn count_candidates(count: usize) {
    CANDIDATES.fetch_add(count as u64, Ordering::Relaxed);
}

#[inline]
pub(crate) fn count_match() {
    MATCHED.fetch_add(1, Ordering::Relaxed);
}

/// Starts/resets a traced cascade pass; a no-op when the env var is absent.
pub(crate) fn start() {
    let enabled = std::env::var_os("MEGI_TRACE_PHASES").is_some();
    ENABLED.store(enabled, Ordering::Relaxed);
    if enabled {
        for counter in [
            &INDEX_NS,
            &MATCH_NS,
            &CASCADE_NS,
            &COMPUTE_NS,
            &SHARING_NS,
            &PSEUDO_NS,
        ] {
            counter.store(0, Ordering::Relaxed);
        }
        ELEMENTS.store(0, Ordering::Relaxed);
        CANDIDATES.store(0, Ordering::Relaxed);
        MATCHED.store(0, Ordering::Relaxed);
    }
}

#[inline]
pub(crate) fn enabled() -> bool {
    ENABLED.load(Ordering::Relaxed)
}

#[inline]
pub(crate) fn add(counter: &AtomicU64, elapsed: Duration) {
    counter.fetch_add(
        elapsed.as_nanos().min(u64::MAX as u128) as u64,
        Ordering::Relaxed,
    );
}

#[inline]
pub(crate) fn count_element() {
    ELEMENTS.fetch_add(1, Ordering::Relaxed);
}

/// Prints the accumulated substage times and disables tracing for this pass.
pub(crate) fn report(label: &str) {
    if !enabled() {
        return;
    }
    let ms = |counter: &AtomicU64| counter.load(Ordering::Relaxed) as f64 / 1_000_000.0;
    eprintln!(
        "css profile {label}: elements={} index={:.1}ms match={:.1}ms cascade={:.1}ms sharing={:.1}ms compute={:.1}ms pseudo={:.1}ms candidates={} matched={}",
        ELEMENTS.load(Ordering::Relaxed),
        ms(&INDEX_NS),
        ms(&MATCH_NS),
        ms(&CASCADE_NS),
        ms(&SHARING_NS),
        ms(&COMPUTE_NS),
        ms(&PSEUDO_NS),
        CANDIDATES.load(Ordering::Relaxed),
        MATCHED.load(Ordering::Relaxed),
    );

    ENABLED.store(false, Ordering::Relaxed);
}
