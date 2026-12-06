//! Leaf parallel execution helpers for display-list construction (M8).
//!
//! Pure leaf module (never imports `blocks`, `inline`, `stacking`, or
//! `display_list`), keeping the `painter` module graph strictly acyclic.

use std::cell::RefCell;
use std::sync::atomic::AtomicUsize;

use super::PaintResources;
use megi_display::{DisplayList, HitRegion, RegionCollector};

/// Minimum sibling items/boxes required to spawn parallel paint workers.
pub(crate) const MIN_PARALLEL_PAINT_ITEMS: usize = 16;

/// Upper bound on parallel worker threads for one paint pass.
pub(crate) const DEFAULT_MAX_PARALLEL_WORKERS: usize = 8;

/// Returns the default worker count clamped to `1..=DEFAULT_MAX_PARALLEL_WORKERS`.
pub fn default_parallel_threads() -> usize {
    std::thread::available_parallelism()
        .map(|count| count.get())
        .unwrap_or(1)
        .clamp(1, DEFAULT_MAX_PARALLEL_WORKERS)
}

/// Runs `paint_item` across contiguous chunks of `items` in `std::thread::scope`,
/// appending each worker's [`DisplayList`] and [`HitRegion`]s into `list` and
/// `resources.regions` in exact slice order `0..workers`.
pub(crate) fn run_parallel_paint<T, F>(
    items: &[T],
    list: &mut DisplayList,
    resources: &PaintResources<'_>,
    paint_item: F,
) where
    T: Sync,
    F: Fn(&T, &mut DisplayList, &PaintResources<'_>) + Sync,
{
    let workers = resources
        .parallel_threads
        .clamp(1, DEFAULT_MAX_PARALLEL_WORKERS)
        .min(items.len());
    let images = resources.images;
    let backgrounds = resources.backgrounds;
    let viewport = resources.viewport;
    let effects_present = resources.effects_present;
    let active_clip = resources
        .regions
        .and_then(|collector| collector.borrow().active_clip());
    let record_regions = resources.regions.is_some();

    if workers <= 1 {
        let sequential_res = PaintResources {
            images,
            backgrounds,
            regions: resources.regions,
            viewport,
            effects_present,
            parallel_threads: 1,
            text_mask_collectors: AtomicUsize::new(
                resources
                    .text_mask_collectors
                    .load(std::sync::atomic::Ordering::Relaxed),
            ),
            alt_texts: resources.alt_texts,
        };
        for item in items {
            paint_item(item, list, &sequential_res);
        }
        return;
    }

    let chunk_len = items.len().div_ceil(workers);
    let paint_item = &paint_item;
    let worker_outputs: Vec<(DisplayList, Vec<HitRegion>)> = std::thread::scope(|scope| {
        let mut handles = Vec::with_capacity(workers);
        for chunk in items.chunks(chunk_len) {
            handles.push(scope.spawn(move || {
                let collector = record_regions.then(|| {
                    let mut rc = RegionCollector::default();
                    if let Some(clip) = active_clip {
                        rc.push_clip(clip);
                    }
                    RefCell::new(rc)
                });
                let worker_resources = PaintResources {
                    images,
                    backgrounds,
                    regions: collector.as_ref(),
                    viewport,
                    effects_present,
                    // Workers execute their assigned subtrees sequentially.
                    parallel_threads: 1,
                    text_mask_collectors: AtomicUsize::new(0),
                    alt_texts: None,
                };
                let mut local_list =
                    DisplayList::with_capacity(chunk.len().saturating_mul(16).max(64));
                for item in chunk {
                    paint_item(item, &mut local_list, &worker_resources);
                }
                let local_regions = collector
                    .map(|rc| rc.into_inner().take_regions())
                    .unwrap_or_default();
                (local_list, local_regions)
            }));
        }
        handles
            .into_iter()
            .map(|h| h.join().expect("paint worker panicked"))
            .collect()
    });

    let added_items: usize = worker_outputs.iter().map(|(dl, _)| dl.items.len()).sum();
    list.items.reserve(added_items);
    for (local_list, local_regions) in worker_outputs {
        // Worker node tables are local to each chunk: merge remaps their ids
        // into the parent list so references keep resolving after the join.
        list.merge(local_list);
        if let Some(collector) = resources.regions
            && !local_regions.is_empty()
        {
            collector.borrow_mut().extend_regions(local_regions);
        }
    }
}
