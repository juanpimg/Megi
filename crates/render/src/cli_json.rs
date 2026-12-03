//! JSON metadata serialization for the `megi-render` CLI.

use crate::{Args, dom_summary};

pub(crate) fn metadata_json(
    input: &str,
    output: &megi_render::RenderOutput,
    args: &Args,
) -> String {
    let stats = &output.stats;
    let timings = &stats.timings;
    let warnings: Vec<String> = stats.warnings.iter().map(|w| json_string(w)).collect();
    let (element_count, body_text) = dom_summary::dom_summary(&output.document);
    format!(
        concat!(
            "{{\"input\":{},\"output\":{},\"width\":{},\"height\":{},",
            "\"document_url\":{},\"status\":{},\"charset\":{},",
            "\"element_count\":{},\"body_text\":{},",
            "\"document_bytes\":{},\"peak_rss_bytes\":{},\"png_bytes\":{},\"display_items\":{},\"hit_regions\":{},",
            "\"cookies_stored\":{},\"content_encoding\":{},\"referrer_policy\":{},",
            "\"images_loaded\":{},\"images_failed\":{},\"images_capped\":{},\"images_deferred\":{},\"image_bytes\":{},\"svgs_rendered\":{},\"inline_svgs\":{},\"inline_svgs_capped\":{},",
            "\"background_images_loaded\":{},\"background_images_failed\":{},\"background_bytes\":{},",
            "\"fonts_loaded\":{},\"fonts_skipped\":{},\"fonts_failed\":{},\"font_bytes\":{},",
            "\"scripts_executed\":{},\"scripts_skipped\":{},\"scripts_parsed\":{},\"scripts_reused\":{},\"scripts_failed\":{},\"script_bytes\":{},\"console_entries\":{},\"console_errors\":{},",
            "\"script_events\":{},\"script_tasks\":{},\"script_loop_iterations\":{},",
            "\"script_virtual_time_ms\":{},\"script_timers_pending\":{},",
            "\"location_actions\":{},\"history_actions\":{},\"pushed_used\":{},\"pushed_discarded\":{},",
            "\"external_stylesheets\":{},\"inline_stylesheets\":{},\"css_bytes\":{},",
            "\"timings_us\":{{\"fetch\":{},\"decode_parse\":{},\"styles\":{},\"styles_pre_script\":{},\"styles_fetch\":{},\"fonts\":{},\"images\":{},",
            "\"backgrounds\":{},\"scripting\":{},\"event_loop\":{},\"layout\":{},",
            "\"paint\":{},\"raster\":{},\"total\":{}}},",
            "\"warnings\":[{}]}}"
        ),
        json_string(input),
        json_string(&args.output.display().to_string()),
        output.pixmap.width,
        output.pixmap.height,
        json_string(&output.document_url.as_str()),
        stats
            .status
            .map_or_else(|| "null".to_string(), |status| status.to_string()),
        json_string(&stats.charset),
        element_count,
        json_string(&body_text),
        stats.document_bytes,
        stats.peak_rss_bytes,
        output.png.len(),
        stats.display_items,
        stats.hit_regions,
        stats.cookies_stored,
        stats
            .content_encoding
            .as_deref()
            .map_or_else(|| "null".to_string(), json_string),
        stats
            .referrer_policy
            .as_deref()
            .map_or_else(|| "null".to_string(), json_string),
        stats.images_loaded,
        stats.images_failed,
        stats.images_capped,
        stats.images_deferred,
        stats.image_bytes,
        stats.svgs_rendered,
        stats.inline_svgs,
        stats.inline_svgs_capped,
        stats.background_images_loaded,
        stats.background_images_failed,
        stats.background_bytes,
        stats.fonts_loaded,
        stats.fonts_skipped,
        stats.fonts_failed,
        stats.font_bytes,
        stats.scripts_executed,
        stats.scripts_skipped,
        stats.scripts_parsed,
        stats.scripts_reused,
        stats.scripts_failed,
        stats.script_bytes,
        stats.console.len(),
        stats.console_errors,
        stats.script_events,
        stats.script_tasks,
        stats.script_loop_iterations,
        stats.script_virtual_time_ms,
        stats.script_timers_pending,
        stats.location_actions,
        stats.history_actions,
        stats.pushed_used,
        stats.pushed_discarded,
        stats.external_stylesheets,
        stats.inline_stylesheets,
        stats.css_bytes,
        timings.fetch.as_micros(),
        timings.decode_parse.as_micros(),
        timings.styles.as_micros(),
        timings.styles_pre_script.as_micros(),
        timings.styles_fetch.as_micros(),
        timings.fonts.as_micros(),
        timings.images.as_micros(),
        timings.backgrounds.as_micros(),
        timings.scripting.as_micros(),
        timings.event_loop.as_micros(),
        timings.layout.as_micros(),
        timings.paint.as_micros(),
        timings.raster.as_micros(),
        timings.total.as_micros(),
        warnings.join(","),
    )
}

/// Minimal JSON string escaping (quotes, backslashes and control characters).
fn json_string(value: &str) -> String {
    let mut out = String::with_capacity(value.len() + 2);
    out.push('"');
    for ch in value.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            other if (other as u32) < 0x20 => {
                out.push_str(&format!("\\u{:04x}", other as u32));
            }
            other => out.push(other),
        }
    }
    out.push('"');
    out
}
