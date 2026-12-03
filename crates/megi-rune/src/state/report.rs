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
    /// Scripts dropped before execution (size cap, unsupported type, fetch error).
    pub scripts_skipped: usize,
    /// Captured `console.*` entries (level + message).
    pub console: Vec<(String, String)>,
    /// Console errors reported by page scripts.
    pub console_errors: usize,
    /// Paint items in the display list.
    pub display_items: usize,
    /// Requests observed by the loader.
    pub requests: usize,
    /// Peak resident set size at the end of the render.
    pub peak_rss_bytes: u64,
    /// One row per request, newest first as the loader recorded them.
    pub network: Vec<NetworkEntry>,
}

/// A loader observation flattened for the Network tab.
#[derive(Clone, Debug, Default)]
pub struct NetworkEntry {
    pub method: String,
    pub url: String,
    pub status: u16,
    pub content_type: String,
    pub bytes: usize,
    pub from_cache: bool,
    pub duration_ms: f32,
    pub error: Option<String>,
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
            console: stats
                .console
                .iter()
                .map(|m| (m.level.clone(), m.message.clone()))
                .collect(),
            document_bytes: stats.document_bytes,
            css_bytes: stats.css_bytes,
            external_stylesheets: stats.external_stylesheets,
            scripts_executed: stats.scripts_executed,
            scripts_skipped: stats.scripts_skipped,
            console_errors: stats.console_errors,
            display_items: stats.display_items,
            requests: stats.network.len(),
            peak_rss_bytes: stats.peak_rss_bytes,
            network: stats
                .network
                .iter()
                .map(|event| NetworkEntry {
                    method: event.method.clone(),
                    url: event.url.clone(),
                    status: event.status,
                    content_type: event.content_type.clone(),
                    bytes: event.encoded_bytes,
                    from_cache: event.from_cache,
                    duration_ms: event.duration.as_secs_f32() * 1000.0,
                    error: event.error.clone(),
                })
                .collect(),
        }
    }
}
