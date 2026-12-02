//! Observability of one render, flattened so the worker can send it to the shell.
//!
//! `RenderStats` carries far more than the panel shows and lives in the render crate, so the
//! worker projects the useful parts into this flat record and sends that across the channel.
//! Timings stay in microseconds; the panel divides by 1000 for display.

use megi_webview::render::RenderStats;

/// One render's observability data, flattened for the devtools panel.
#[derive(Clone, Debug, Default)]
pub struct DevToolsReport {
    /// `(label, microseconds)` per pipeline stage, in pipeline order.
    pub timings: Vec<(&'static str, u64)>,
    /// Non-fatal warnings raised while rendering.
    pub warnings: Vec<String>,
    /// Main-document size in bytes.
    pub document_bytes: usize,
    /// Author CSS bytes (inline + external + imported).
    pub css_bytes: usize,
    /// External stylesheets applied.
    pub external_stylesheets: usize,
    /// Scripts that ran.
    pub scripts_executed: usize,
    /// Console errors reported by page scripts.
    pub console_errors: usize,
    /// Paint items in the display list.
    pub display_items: usize,
    /// Requests observed by the loader.
    pub requests: usize,
}

impl DevToolsReport {
    /// Projects the parts of `stats` the panel shows.
    pub(crate) fn from_stats(stats: &RenderStats) -> Self {
        let t = &stats.timings;
        let micros = |d: std::time::Duration| u64::try_from(d.as_micros()).unwrap_or(u64::MAX);
        Self {
            timings: vec![
                ("fetch", micros(t.fetch)),
                ("decode+parse", micros(t.decode_parse)),
                ("styles", micros(t.styles)),
                ("styles_fetch", micros(t.styles_fetch)),
                ("fonts", micros(t.fonts)),
                ("images", micros(t.images)),
                ("backgrounds", micros(t.backgrounds)),
                ("scripting", micros(t.scripting)),
                ("event_loop", micros(t.event_loop)),
                ("layout", micros(t.layout)),
                ("paint", micros(t.paint)),
                ("raster", micros(t.raster)),
                ("total", micros(t.total)),
            ],
            warnings: stats.warnings.clone(),
            document_bytes: stats.document_bytes,
            css_bytes: stats.css_bytes,
            external_stylesheets: stats.external_stylesheets,
            scripts_executed: stats.scripts_executed,
            console_errors: stats.console_errors,
            display_items: stats.display_items,
            requests: stats.network.len(),
        }
    }
}
