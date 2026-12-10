//! Parallel pre-rasterization of unique SVG payloads for the image wave.

use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::sync::Arc;

use crate::svg_assets;

/// Content-addressed key for the per-batch image cache.
pub(super) fn payload_cache_key(content_type: &str, bytes: &[u8]) -> u64 {
    let mut hasher = DefaultHasher::new();
    bytes.hash(&mut hasher);
    content_type
        .split(';')
        .next()
        .unwrap_or("")
        .trim()
        .hash(&mut hasher);
    hasher.finish()
}

/// A pre-rendered SVG and the CPU time spent rendering it.
pub(super) type PreRenderedSvg = (
    Result<svg_assets::RenderedSvg, megi_svg::SvgError>,
    std::time::Duration,
);

/// Rasterizes the selected SVG payloads in parallel.
///
/// Returns a resource-index → task-slot map and the results in task order. The
/// caller applies them sequentially, so decoded-pixel budgets, cache hits and
/// warnings keep the exact document order of the single-threaded loop; only the
/// rasterization itself runs concurrently.
pub(super) fn pre_render_svgs<E>(
    resources: &[Result<Arc<megi_net::Resource>, E>],
    fonts: Option<&megi_fonts::FontDatabase>,
) -> (Vec<Option<usize>>, Vec<Option<PreRenderedSvg>>) {
    let mut slots: Vec<Option<usize>> = (0..resources.len()).map(|_| None).collect();
    let mut tasks: Vec<(usize, &[u8])> = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for (index, resource) in resources.iter().enumerate() {
        if let Ok(resource) = resource
            && svg_assets::looks_like_svg(&resource.content_type, &resource.bytes)
            && seen.insert(payload_cache_key(&resource.content_type, &resource.bytes))
        {
            slots[index] = Some(tasks.len());
            tasks.push((index, resource.bytes.as_slice()));
        }
    }
    let threads = std::thread::available_parallelism()
        .map(|count| count.get())
        .unwrap_or(1)
        .min(4)
        .min(tasks.len());
    let mut results: Vec<Option<PreRenderedSvg>> = (0..tasks.len()).map(|_| None).collect();
    if threads <= 1 {
        return (slots, results);
    }
    let started = std::time::Instant::now();
    let chunk = tasks.len().div_ceil(threads);
    std::thread::scope(|scope| {
        for (task_chunk, result_chunk) in tasks.chunks(chunk).zip(results.chunks_mut(chunk)) {
            scope.spawn(move || {
                for ((_, bytes), result) in task_chunk.iter().zip(result_chunk.iter_mut()) {
                    let started = std::time::Instant::now();
                    *result = Some((svg_assets::render(bytes, fonts), started.elapsed()));
                }
            });
        }
    });
    if std::env::var_os("MEGI_TRACE_PHASES").is_some() {
        eprintln!(
            "svg pre-render: tasks={} threads={} wall={:?}",
            tasks.len(),
            threads,
            started.elapsed()
        );
    }
    (slots, results)
}
