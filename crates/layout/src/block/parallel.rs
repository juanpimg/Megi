//! Leaf parallel execution helpers for BFC child layout (M8).
//!
//! Pure leaf module (never imports `block::core`), keeping the `block` module
//! graph strictly acyclic.

use std::cell::Cell;

use crate::box_tree::LayoutBox;
use crate::inline::TextMeasurer;
use megi_css::Position;

/// Minimum contiguous in-flow children before spawning parallel BFC workers.
pub(crate) const MIN_PARALLEL_BLOCK_CHILDREN: usize = 16;

/// Upper bound on parallel worker threads for one BFC container.
pub(crate) const DEFAULT_MAX_PARALLEL_WORKERS: usize = 8;

thread_local! {
    static PARALLEL_LAYOUT_THREADS: Cell<usize> = const { Cell::new(1) };
}

/// Returns the active parallel worker budget for the current thread.
pub(crate) fn active_parallel_threads() -> usize {
    PARALLEL_LAYOUT_THREADS.with(Cell::get)
}

/// Runs `f` with `PARALLEL_LAYOUT_THREADS` set to `threads`, restoring on drop.
pub(crate) fn with_parallel_threads<R>(threads: usize, f: impl FnOnce() -> R) -> R {
    struct Guard(usize);
    impl Drop for Guard {
        fn drop(&mut self) {
            PARALLEL_LAYOUT_THREADS.with(|cell| cell.set(self.0));
        }
    }
    let prev = PARALLEL_LAYOUT_THREADS
        .with(|cell| cell.replace(threads.clamp(1, DEFAULT_MAX_PARALLEL_WORKERS)));
    let _guard = Guard(prev);
    f()
}

/// Returns `true` when `subtree` can be laid out at `border_top_y = 0.0` and
/// then translated down by `(0.0, border_top_y)` identically to in-place layout.
///
/// Subtrees with `position: fixed`, escaping `position: absolute` boxes (not
/// contained by a positioned ancestor inside `subtree`), or CSS `transform` are
/// kept on the sequential loop.
pub(crate) fn is_parallel_safe_subtree(subtree: &LayoutBox) -> bool {
    let mut stack: Vec<(&LayoutBox, bool)> = vec![(subtree, false)];
    while let Some((node, has_positioned_ancestor)) = stack.pop() {
        let mut next_positioned = has_positioned_ancestor;
        if let Some(style) = node.style.as_ref() {
            if style.has_transform() {
                return false;
            }
            match style.position {
                Position::Fixed => return false,
                Position::Absolute => {
                    if !has_positioned_ancestor {
                        return false;
                    }
                    next_positioned = true;
                }
                Position::Relative | Position::Sticky => {
                    next_positioned = true;
                }
                Position::Static => {}
            }
        }
        for child in &node.children {
            stack.push((child, next_positioned));
        }
    }
    true
}

/// Executes `worker_fn` across contiguous mutable slices of `run` in `std::thread::scope`.
pub(crate) fn run_parallel_slice<F>(
    run: &mut [LayoutBox],
    workers: usize,
    parent_depth: usize,
    depth_cell_set: fn(usize) -> usize,
    measurer: &dyn TextMeasurer,
    worker_fn: F,
) where
    F: Fn(&mut LayoutBox, &dyn TextMeasurer) + Sync,
{
    let workers = workers
        .clamp(1, DEFAULT_MAX_PARALLEL_WORKERS)
        .min(run.len());
    if workers <= 1 {
        let owned_worker = measurer.worker_measurer();
        let active_measurer: &dyn TextMeasurer = owned_worker.as_deref().unwrap_or(measurer);
        for child in run.iter_mut() {
            worker_fn(child, active_measurer);
        }
        return;
    }

    let chunk_len = run.len().div_ceil(workers);
    let worker_fn = &worker_fn;
    std::thread::scope(|scope| {
        let mut handles = Vec::with_capacity(workers);
        for chunk in run.chunks_mut(chunk_len) {
            handles.push(scope.spawn(move || {
                struct DepthRestore(usize, fn(usize) -> usize);
                impl Drop for DepthRestore {
                    fn drop(&mut self) {
                        (self.1)(self.0);
                    }
                }
                let prev_depth = depth_cell_set(parent_depth);
                let _restore = DepthRestore(prev_depth, depth_cell_set);
                // Nested containers inside a worker execute sequentially on that worker.
                with_parallel_threads(1, || {
                    let owned_worker = measurer.worker_measurer();
                    let active_measurer: &dyn TextMeasurer =
                        owned_worker.as_deref().unwrap_or(measurer);
                    for child in chunk.iter_mut() {
                        worker_fn(child, active_measurer);
                    }
                });
            }));
        }
        for handle in handles {
            handle.join().expect("layout worker panicked");
        }
    });
}
