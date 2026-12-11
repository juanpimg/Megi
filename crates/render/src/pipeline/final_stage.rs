//! Final pipeline stage: layout, paint, raster, stats assembly and stage orchestration.
//!
//! The stage bodies are moved verbatim from `lib.rs`; only signatures and state (un)packing
//! were added to keep the file within size caps.

#[cfg(feature = "js")]
use std::sync::{Arc, Mutex};
#[cfg(feature = "js")]
use std::time::Duration;
use std::time::Instant;

use crate::PerformanceBudget;

use std::collections::HashMap;

#[cfg(feature = "js")]
use megi_core::Document;
use megi_core::NodeId;
#[cfg(feature = "js")]
use megi_net::{ResourceLoader, Scheme, Url};

use super::state::{ParsedDocumentInput, ResourceStageOutput, ScriptStats};
#[cfg(feature = "js")]
use super::url::FrameRenderContext;
#[cfg(feature = "js")]
use crate::RenderOptions;
#[cfg(feature = "js")]
use crate::frames;
use crate::{RenderError, RenderOutput, RenderStats, RenderTimings};

#[cfg(feature = "js")]
pub(crate) fn render_pre_scripted_document(
    document: Document,
    document_url: Url,
    options: &RenderOptions,
    frame_depth: usize,
    frame_ctx: FrameRenderContext,
    budget: &mut frames::FrameBudget,
) -> Result<RenderOutput, RenderError> {
    let total_start = Instant::now();
    #[cfg(feature = "js")]
    let opaque_origin = frame_ctx
        .sandbox_flags
        .is_some_and(|flags| !flags.allow_same_origin);
    #[cfg(not(feature = "js"))]
    let opaque_origin = false;

    let cookie_jar = if opaque_origin {
        None
    } else {
        options.cookie_jar.clone().or_else(|| {
            options
                .cookies
                .then(|| Arc::new(Mutex::new(megi_net::CookieJar::new())))
        })
    };
    let subresource_origin = if opaque_origin {
        None
    } else {
        options
            .origin
            .clone()
            .or_else(|| match document_url.scheme() {
                Scheme::Http | Scheme::Https => {
                    megi_net::Origin::from_url(&document_url).map(|o| o.as_str())
                }
                Scheme::File | Scheme::Data => None,
            })
    };
    let mut subresource_fetch_options = options.fetch_options.clone();
    subresource_fetch_options.cookie_jar = cookie_jar.clone();
    subresource_fetch_options.origin = subresource_origin;
    let mut loader = ResourceLoader::with_options(subresource_fetch_options);
    loader.set_allow_file(document_url.is_file());
    loader.set_mixed_content_context(Some(document_url.scheme()));
    let referrer_policy = megi_net::ReferrerPolicy::default();
    loader.set_referrer(Some(megi_net::ReferrerConfig::with_policy(
        document_url.clone(),
        referrer_policy,
    )));

    // #1632/frame budget: reuse the shared budget threaded through the recursion.
    render_parsed_document_inner(ParsedDocumentInput {
        budget,
        document,
        document_url,
        document_headers: &[],
        options,
        loader,
        cookie_jar,
        referrer_policy,
        source_mentions_svg: true,
        document_bytes: 0,
        charset: "utf-8".to_owned(),
        status: None,
        initial_warning: None,
        content_encoding: None,
        limit_violations: megi_html::LimitViolations::default(),
        cache: None,
        shared_http_cache: None,
        shared_css_cache: None,
        frame_depth,
        frame_ctx,
        fetch_time: Duration::ZERO,
        decode_parse_time: Duration::ZERO,
        total_start,
    })
}

/// Runs the four pipeline stages in order over one parsed document.
pub(crate) fn render_parsed_document_inner(
    input: ParsedDocumentInput<'_>,
) -> Result<RenderOutput, RenderError> {
    let (input, script_ctx, script_stats) = super::script::run_script_stage(input)?;
    let (input, resources) = super::resources::run_resource_stage(input, script_ctx)?;
    finish_render(input, script_stats, resources)
}

/// Reports resident set size between stages when `MEGI_TRACE_PHASES=1` is set.
///
/// A page that dies of an allocation failure gives a bare "memory allocation failed"; this
/// says which stage was holding the gigabytes (#perf-audit).
pub(crate) fn trace_phase(name: &str) {
    if std::env::var_os("MEGI_TRACE_PHASES").is_none() {
        return;
    }
    let rss = std::fs::read_to_string("/proc/self/status")
        .ok()
        .and_then(|status| {
            status
                .lines()
                .find_map(|line| line.strip_prefix("VmRSS:"))
                .and_then(|value| value.split_whitespace().next()?.parse::<u64>().ok())
        })
        .unwrap_or(0);
    let hwm = crate::memory::peak_rss_bytes() / (1024 * 1024);
    eprintln!("phase: {name} rss={} MB hwm={hwm} MB", rss / 1024);
}

/// Lays out, paints, rasterizes and assembles the final `RenderOutput`.
fn finish_render(
    input: ParsedDocumentInput<'_>,
    script: ScriptStats,
    resources: ResourceStageOutput,
) -> Result<RenderOutput, RenderError> {
    let ParsedDocumentInput {
        document,
        document_url,
        document_headers: _,
        options,
        loader,
        cookie_jar,
        referrer_policy,
        source_mentions_svg: _,
        document_bytes,
        charset,
        status,
        initial_warning: _,
        content_encoding,
        limit_violations,
        cache,
        shared_http_cache,
        shared_css_cache: _,
        frame_depth: _,
        frame_ctx: _,
        budget: _,
        fetch_time,
        decode_parse_time,
        total_start,
    } = input;
    let ScriptStats {
        styles_pre_script,
        styles_fetch,
        script_bytes,
        scripting_time,
        scripts_executed,
        scripts_skipped,
        scripts_parsed,
        scripts_reused,
        scripts_failed,
        console,
        script_tasks,
        script_loop_iterations,
        script_virtual_time_ms,
        script_events,
        script_timers_pending,
        event_loop_time,
        location_actions,
        history_actions,
        notifications,
        print_requested,
        script_limited,
    } = script;
    let ResourceStageOutput {
        warnings,
        inline_svg_report,
        style_summary,
        styles,
        pseudo_styles,
        styles_time,
        fonts_time,
        images_time,
        backgrounds_time,
        fonts_loaded,
        fonts_skipped,
        fonts_failed,
        font_bytes,
        measurer,
        loaded_images,
        loaded_backgrounds,
        mut video_tracks,
    } = resources;

    trace_phase("resources");
    let layout_start = Instant::now();
    // Mix font identities (not just the count) so a caller-shared cache cannot reuse
    // metrics computed with a different font file (#1218).
    let font_digest = measurer.database().identity_digest();
    let viewport = megi_layout::Rect::new(
        0.0,
        0.0,
        options.viewport.width as f32,
        options.viewport.height as f32,
    );
    // A band keeps the layout viewport (so `vh`/percentages and line breaking match a
    // full render) and narrows only the paint viewport and raster canvas.
    let band_top = options.scroll_y.max(0.0);
    let raster_height_css = options.raster_height.unwrap_or(options.viewport.height);
    let paint_viewport = megi_layout::Rect::new(
        0.0,
        band_top,
        options.viewport.width as f32,
        raster_height_css as f32,
    );
    let threads = options
        .execution_profile
        .resolved_threads(options.parallel_threads);
    let (layout_root, cache_layout_hit) = if let Some(cache) = cache {
        cache
            .get_or_compute_layout_with_pseudos(
                &document,
                &styles,
                &pseudo_styles,
                viewport,
                &measurer,
                &loaded_images.sizes,
                font_digest,
            )
            .ok_or(RenderError::LayoutFailed)?
    } else if threads > 1 {
        let root = megi_layout::layout_document_with_measurer_and_pseudos_parallel(
            &document,
            &styles,
            &pseudo_styles,
            viewport,
            &measurer,
            Some(&loaded_images.sizes),
            threads,
        )
        .ok_or(RenderError::LayoutFailed)?;
        (root, false)
    } else {
        let root = megi_layout::layout_document_with_measurer_and_pseudos(
            &document,
            &styles,
            &pseudo_styles,
            viewport,
            &measurer,
            Some(&loaded_images.sizes),
        )
        .ok_or(RenderError::LayoutFailed)?;
        (root, false)
    };
    let layout_time = layout_start.elapsed();
    crate::media_mse::finalize_video_tracks(&layout_root, band_top, &mut video_tracks);

    let paint_start = Instant::now();
    // Additive hit-testing: the painter records `HitRegion`s while emitting the same
    // display-list items, so the rasterized pixels/PNG are byte-identical.
    // Broken images keep their `alt` text for the placeholder: paint has no document
    // of its own, so hand it a small side table keyed by node id (#2390).
    let alt_texts: HashMap<NodeId, String> = document
        .descendants(document.root())
        .filter_map(|node_id| {
            let element = document.node(node_id).as_element()?;
            if !element.local_name.eq_ignore_ascii_case("img") {
                return None;
            }
            let alt_owned = element.get_attribute("alt")?;
            let alt = alt_owned.trim();
            if alt.is_empty() {
                return None;
            }
            Some((node_id, alt.to_owned()))
        })
        .collect();
    let alt_texts = if alt_texts.is_empty() {
        None
    } else {
        Some(&alt_texts)
    };
    let (display_list, hit_regions) = if threads > 1 {
        megi_paint::build_display_list_with_hit_regions_parallel_and_alt_texts(
            &layout_root,
            paint_viewport,
            &loaded_images.store,
            &loaded_backgrounds.images,
            threads,
            alt_texts,
        )
    } else {
        megi_paint::build_display_list_with_hit_regions_and_alt_texts(
            &layout_root,
            paint_viewport,
            &loaded_images.store,
            &loaded_backgrounds.images,
            alt_texts,
        )
    };
    let display_items = display_list.items.len();
    let paint_time = paint_start.elapsed();

    let raster_start = Instant::now();
    // DPR boundary: layout, hit regions and `RenderOutput::display_list` stay in CSS
    // pixels; only the raster copy of the display list is scaled. Identity keeps
    // the existing borrow (and the byte-identical golden output).
    let raster_scale = megi_display::RasterScale::new(options.raster_scale);
    trace_phase("pre-raster");
    let pixmap = super::raster_stage::rasterize(
        &display_list,
        options.viewport,
        band_top,
        raster_height_css,
        raster_scale,
        threads,
        measurer.database(),
    )?;
    trace_phase("rastered");
    let raster_time = raster_start.elapsed();
    // Encode the deterministic PNG eagerly unless the caller asked to skip it because it
    // will paint overlays on the pixmap and encode once at the end (`--chrome`/`--find`).
    let png = if options.encode_png {
        let png = pixmap.to_png();
        trace_phase("png");
        if png.is_empty() {
            return Err(RenderError::LayoutFailed);
        }
        png
    } else {
        Vec::new()
    };

    // Band frames expose hit regions relative to the band (CSS px), clipped to it.
    let hit_regions: Vec<megi_display::HitRegion> =
        if band_top > 0.0 || options.raster_height.is_some() {
            let clip_bottom = band_top + raster_height_css as f32;
            hit_regions
                .into_iter()
                .filter_map(|mut region| {
                    let top = region.rect.y.max(band_top);
                    let bottom = (region.rect.y + region.rect.height).min(clip_bottom);
                    if bottom <= top {
                        return None;
                    }
                    region.rect.y = top - band_top;
                    region.rect.height = bottom - top;
                    Some(region)
                })
                .collect()
        } else {
            hit_regions
        };
    let mut budget_check = Vec::new();
    let hit_region_count = hit_regions.len();
    let cookies_stored = cookie_jar
        .as_ref()
        .map(|jar| {
            jar.lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .len()
        })
        .unwrap_or(0);
    let referrer_policy_name = Some(referrer_policy.as_str().to_owned());
    let console_errors = console
        .iter()
        .filter(|entry| entry.level == "error")
        .count();
    let total = total_start.elapsed();
    let location_action_count = location_actions.len();
    let history_action_count = history_actions.len();
    let measured = RenderTimings {
        fetch: fetch_time,
        decode_parse: decode_parse_time,
        styles: styles_time,
        styles_pre_script,
        styles_fetch,
        fonts: fonts_time,
        images: images_time,
        backgrounds: backgrounds_time,
        scripting: scripting_time
            .checked_sub(event_loop_time)
            .unwrap_or_default(),
        event_loop: event_loop_time,
        layout: layout_time,
        paint: paint_time,
        raster: raster_time,
        total,
    };

    if let Some(ref http_cache) = shared_http_cache {
        loader.export_shared_cache(http_cache);
    }

    Ok(RenderOutput {
        png,
        pixmap,
        document,
        styles,
        layout: layout_root,
        display_list,
        hit_regions,
        document_url,
        location_actions,
        history_actions,
        notifications,
        print_requested,
        video_tracks,
        stats: RenderStats {
            network: {
                let mut events = Vec::new();
                loader.append_network_events_to(&mut events);
                events
            },
            document_bytes,
            charset,
            status,
            external_stylesheets: style_summary.external_stylesheets,
            inline_stylesheets: style_summary.inline_stylesheets,
            css_bytes: style_summary.css_bytes,
            imports_loaded: style_summary.imports_loaded,
            imports_skipped: style_summary.imports_skipped,
            max_import_depth: style_summary.max_import_depth,
            media_skipped: style_summary.media_skipped,
            images_loaded: loaded_images.loaded,
            images_failed: loaded_images.failed,
            images_capped: loaded_images.capped,
            images_deferred: loaded_images.deferred,
            image_bytes: loaded_images.downloaded_bytes,
            background_images_loaded: loaded_backgrounds.loaded,
            background_images_failed: loaded_backgrounds.failed,
            background_bytes: loaded_backgrounds.downloaded_bytes,
            svgs_rendered: loaded_images.svgs_rendered + loaded_backgrounds.svgs_rendered,
            inline_svgs: inline_svg_report.replaced,
            inline_svgs_capped: inline_svg_report.skipped,
            fonts_loaded,
            fonts_skipped,
            fonts_failed,
            font_bytes,
            scripts_executed,
            scripts_skipped,
            scripts_parsed,
            scripts_reused,
            scripts_failed,
            script_bytes,
            console,
            console_errors,
            script_tasks,
            script_loop_iterations,
            script_virtual_time_ms,
            script_events,
            script_timers_pending,
            location_actions: location_action_count,
            script_limited,
            history_actions: history_action_count,
            pushed_used: loader.pushed_used(),
            pushed_discarded: loader.pushed_discarded(),
            display_items,
            hit_regions: hit_region_count,
            cookies_stored,
            content_encoding,
            referrer_policy: referrer_policy_name,
            limit_violations,
            cache_layout_hit,
            timings: measured,
            peak_rss_bytes: {
                let peak = crate::memory::peak_rss_bytes();
                budget_check.extend(PerformanceBudget::default().check_rss(peak));
                peak
            },
            warnings: {
                let mut all = warnings;
                all.extend(PerformanceBudget::default().check(&measured));
                all.extend(budget_check);
                all
            },
        },
    })
}
