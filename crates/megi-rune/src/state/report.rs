use megi_webview::render::RenderStats;

#[derive(Clone, Debug, Default)]
pub struct DevToolsReport {
    pub timings: Vec<(&'static str, u64)>,

    pub warnings: Vec<String>,

    pub document_bytes: usize,
    /// Author CSS bytes (inline + external + imported).
    pub css_bytes: usize,

    pub external_stylesheets: usize,

    pub scripts_executed: usize,

    pub console_errors: usize,

    pub display_items: usize,

    pub requests: usize,
}

impl DevToolsReport {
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
