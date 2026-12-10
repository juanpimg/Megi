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
static RESOLVED: AtomicU64 = AtomicU64::new(0);
static SHARED: AtomicU64 = AtomicU64::new(0);
static CROSS_SHARED: AtomicU64 = AtomicU64::new(0);
static EVALUATED: AtomicU64 = AtomicU64::new(0);
static SLOW_CAND: AtomicU64 = AtomicU64::new(0);
static TAG_CAND: AtomicU64 = AtomicU64::new(0);
static CLASS_CAND: AtomicU64 = AtomicU64::new(0);
static ID_CAND: AtomicU64 = AtomicU64::new(0);
static ATTR_CAND: AtomicU64 = AtomicU64::new(0);
static SLOW_RULES: AtomicU64 = AtomicU64::new(0);
static TAG_RULES: AtomicU64 = AtomicU64::new(0);
static CLASS_RULES: AtomicU64 = AtomicU64::new(0);
static ID_RULES: AtomicU64 = AtomicU64::new(0);
static ATTR_RULES: AtomicU64 = AtomicU64::new(0);
pub(crate) static SHARE_PROBES: AtomicU64 = AtomicU64::new(0);
pub(crate) static SHARE_STRONG: AtomicU64 = AtomicU64::new(0);
pub(crate) static SHARE_CROSS: AtomicU64 = AtomicU64::new(0);
pub(crate) static SHARE_EVALS: AtomicU64 = AtomicU64::new(0);
pub(crate) static SHARE_CTX: AtomicU64 = AtomicU64::new(0);
pub(crate) static SHARE_CAND: AtomicU64 = AtomicU64::new(0);
pub(crate) static SHARE_SKIP: AtomicU64 = AtomicU64::new(0);
pub(crate) static SHARE_EVAL_UNSAFE: AtomicU64 = AtomicU64::new(0);
pub(crate) static SHARE_EVAL_DIFF: AtomicU64 = AtomicU64::new(0);
pub(crate) static SHARE_UNSAFE_SIBLING: AtomicU64 = AtomicU64::new(0);
pub(crate) static SHARE_UNSAFE_SUBJECT_POS: AtomicU64 = AtomicU64::new(0);
pub(crate) static SHARE_UNSAFE_ANCESTOR_POS: AtomicU64 = AtomicU64::new(0);
pub(crate) static SHARE_UNSAFE_TREE: AtomicU64 = AtomicU64::new(0);
pub(crate) static SHARE_UNSAFE_OTHER: AtomicU64 = AtomicU64::new(0);
pub(crate) static SHARE_REVAL_NS: AtomicU64 = AtomicU64::new(0);
pub(crate) static SHARE_BUILD_NS: AtomicU64 = AtomicU64::new(0);
pub(crate) static SHARE_DIFF_TAG: AtomicU64 = AtomicU64::new(0);
pub(crate) static SHARE_DIFF_CLASS: AtomicU64 = AtomicU64::new(0);
pub(crate) static SHARE_DIFF_ID: AtomicU64 = AtomicU64::new(0);
pub(crate) static SHARE_DIFF_ATTR: AtomicU64 = AtomicU64::new(0);
pub(crate) static SHARE_DIFF_LEN: AtomicU64 = AtomicU64::new(0);

#[inline]
pub(crate) fn bump(counter: &AtomicU64, amount: u64) {
    counter.fetch_add(amount, Ordering::Relaxed);
}

/// Candidate-list contributions by bucket source; only called while tracing.
#[derive(Clone, Copy)]
pub(crate) enum BucketSource {
    Slow,
    Tag,
    Class,
    Id,
    Attribute,
}

#[inline]
pub(crate) fn count_bucket(source: BucketSource, count: usize) {
    let counter = match source {
        BucketSource::Slow => &SLOW_CAND,
        BucketSource::Tag => &TAG_CAND,
        BucketSource::Class => &CLASS_CAND,
        BucketSource::Id => &ID_CAND,
        BucketSource::Attribute => &ATTR_CAND,
    };
    counter.fetch_add(count as u64, Ordering::Relaxed);
}

#[inline]
pub(crate) fn count_indexed_rule(source: BucketSource) {
    let counter = match source {
        BucketSource::Slow => &SLOW_RULES,
        BucketSource::Tag => &TAG_RULES,
        BucketSource::Class => &CLASS_RULES,
        BucketSource::Id => &ID_RULES,
        BucketSource::Attribute => &ATTR_RULES,
    };
    counter.fetch_add(1, Ordering::Relaxed);
}

#[inline]
pub(crate) fn count_shared() {
    SHARED.fetch_add(1, Ordering::Relaxed);
}

#[inline]
pub(crate) fn count_cross_shared() {
    CROSS_SHARED.fetch_add(1, Ordering::Relaxed);
}

#[inline]
pub(crate) fn count_resolved(candidates: usize) {
    RESOLVED.fetch_add(1, Ordering::Relaxed);
    EVALUATED.fetch_add(candidates as u64, Ordering::Relaxed);
}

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
        EVALUATED.store(0, Ordering::Relaxed);
        for counter in [
            &RESOLVED,
            &SHARED,
            &CROSS_SHARED,
            &SLOW_CAND,
            &TAG_CAND,
            &CLASS_CAND,
            &ID_CAND,
            &ATTR_CAND,
            &SLOW_RULES,
            &TAG_RULES,
            &CLASS_RULES,
            &ID_RULES,
            &ATTR_RULES,
            &SHARE_PROBES,
            &SHARE_STRONG,
            &SHARE_CROSS,
            &SHARE_EVALS,
            &SHARE_CTX,
            &SHARE_CAND,
            &SHARE_SKIP,
            &SHARE_EVAL_UNSAFE,
            &SHARE_EVAL_DIFF,
            &SHARE_UNSAFE_SIBLING,
            &SHARE_UNSAFE_SUBJECT_POS,
            &SHARE_UNSAFE_ANCESTOR_POS,
            &SHARE_UNSAFE_TREE,
            &SHARE_UNSAFE_OTHER,
            &SHARE_REVAL_NS,
            &SHARE_BUILD_NS,
            &SHARE_DIFF_TAG,
            &SHARE_DIFF_CLASS,
            &SHARE_DIFF_ID,
            &SHARE_DIFF_ATTR,
            &SHARE_DIFF_LEN,
        ] {
            counter.store(0, Ordering::Relaxed);
        }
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
    eprintln!(
        "css buckets {label}: resolved={} shared={} cross={} evaluated={} candidates={} slow={}/{} tag={}/{} class={}/{} id={}/{} attr={}/{}",
        RESOLVED.load(Ordering::Relaxed),
        SHARED.load(Ordering::Relaxed),
        CROSS_SHARED.load(Ordering::Relaxed),
        EVALUATED.load(Ordering::Relaxed),
        CANDIDATES.load(Ordering::Relaxed),
        SLOW_CAND.load(Ordering::Relaxed),
        SLOW_RULES.load(Ordering::Relaxed),
        TAG_CAND.load(Ordering::Relaxed),
        TAG_RULES.load(Ordering::Relaxed),
        CLASS_CAND.load(Ordering::Relaxed),
        CLASS_RULES.load(Ordering::Relaxed),
        ID_CAND.load(Ordering::Relaxed),
        ID_RULES.load(Ordering::Relaxed),
        ATTR_CAND.load(Ordering::Relaxed),
        ATTR_RULES.load(Ordering::Relaxed),
    );
    eprintln!(
        "css sharing {label}: probes={} strong={} cross={} evals={} ctx={} cand={} skip={} unsafe={} diff={} sib={} subpos={} ancpos={} tree={} other={} reval={:.1}ms build={:.1}ms difftag={} diffclass={} diffid={} diffattr={} difflen={}",
        SHARE_PROBES.load(Ordering::Relaxed),
        SHARE_STRONG.load(Ordering::Relaxed),
        SHARE_CROSS.load(Ordering::Relaxed),
        SHARE_EVALS.load(Ordering::Relaxed),
        SHARE_CTX.load(Ordering::Relaxed),
        SHARE_CAND.load(Ordering::Relaxed),
        SHARE_SKIP.load(Ordering::Relaxed),
        SHARE_EVAL_UNSAFE.load(Ordering::Relaxed),
        SHARE_EVAL_DIFF.load(Ordering::Relaxed),
        SHARE_UNSAFE_SIBLING.load(Ordering::Relaxed),
        SHARE_UNSAFE_SUBJECT_POS.load(Ordering::Relaxed),
        SHARE_UNSAFE_ANCESTOR_POS.load(Ordering::Relaxed),
        SHARE_UNSAFE_TREE.load(Ordering::Relaxed),
        SHARE_UNSAFE_OTHER.load(Ordering::Relaxed),
        ms(&SHARE_REVAL_NS),
        ms(&SHARE_BUILD_NS),
        SHARE_DIFF_TAG.load(Ordering::Relaxed),
        SHARE_DIFF_CLASS.load(Ordering::Relaxed),
        SHARE_DIFF_ID.load(Ordering::Relaxed),
        SHARE_DIFF_ATTR.load(Ordering::Relaxed),
        SHARE_DIFF_LEN.load(Ordering::Relaxed),
    );

    ENABLED.store(false, Ordering::Relaxed);
}
