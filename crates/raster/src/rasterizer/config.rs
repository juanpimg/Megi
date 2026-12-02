use super::*;

/// Configuration for a rasterization pass.
///
/// The default is an opaque white canvas, matching the user-agent canvas color
/// expected by the Phase 4 PNG pipeline (CSS 2.2 §14.2). Setting
/// [`transparent`](Self::transparent) starts from fully transparent pixels
/// instead, which is useful to composite the page onto a custom background or
/// as a layer in a future windowed shell.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RenderConfig {
    /// Canvas color used when [`transparent`](Self::transparent) is `false`.
    pub background: Color,

    pub transparent: bool,
}

impl RenderConfig {
    pub const OPAQUE_WHITE: Self = Self {
        background: Color::WHITE,
        transparent: false,
    };
}

impl Default for RenderConfig {
    fn default() -> Self {
        Self::OPAQUE_WHITE
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RasterStats {
    pub text_items: u64,

    pub shaped_runs: u64,

    pub shaped_run_hits: u64,

    pub glyph_masks_rasterized: u64,

    pub glyph_mask_hits: u64,

    pub blank_glyph_masks: u64,

    pub glyphs_drawn: u64,
}

thread_local! {
    static PARALLEL_BLUR_THREADS: std::cell::Cell<usize> = const { std::cell::Cell::new(1) };
}

pub(crate) fn parallel_blur_threads() -> usize {
    PARALLEL_BLUR_THREADS.with(std::cell::Cell::get)
}

pub(crate) fn with_parallel_blur<R>(threads: usize, f: impl FnOnce() -> R) -> R {
    struct Guard(usize);
    impl Drop for Guard {
        fn drop(&mut self) {
            PARALLEL_BLUR_THREADS.with(|cell| cell.set(self.0));
        }
    }
    let prev = PARALLEL_BLUR_THREADS.with(|cell| cell.replace(threads.max(1)));
    let _guard = Guard(prev);
    f()
}
