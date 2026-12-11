//! Scripting stage: pre-script styles, script execution and the bounded event loop.
//!
//! The stage body is moved verbatim from `lib.rs`; only the surrounding function
//! signature and the state (un)packing were added to keep the file within size caps.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use megi_core::NodeId;

use super::state::{ParsedDocumentInput, ScriptContext, ScriptStats};
use super::styles::document_csp;
use crate::{RenderError, ScriptingMode};
use crate::{frames, scripts, stylesheets};

#[allow(unused_variables)]
// input fields are threaded unchanged to the next stage
// Without `js` the execution block is cfg'd out, so `document`/`loader` and the
// phase timers are never mutated.
#[cfg_attr(not(feature = "js"), allow(unused_mut))]
/// Pre-script styles, bounded JS evaluation and event-loop stage.
pub(crate) fn run_script_stage<'a>(
    input: ParsedDocumentInput<'a>,
) -> Result<(ParsedDocumentInput<'a>, ScriptContext, ScriptStats), RenderError> {
    let ParsedDocumentInput {
        mut document,
        document_url,
        document_headers,
        options,
        mut loader,
        cookie_jar,
        referrer_policy,
        source_mentions_svg,
        document_bytes,
        charset,
        status,
        initial_warning,
        content_encoding,
        limit_violations,
        cache,
        shared_http_cache,
        shared_css_cache,
        frame_depth,
        frame_ctx,
        budget,
        fetch_time,
        decode_parse_time,
        total_start,
    } = input;

    #[cfg(feature = "js")]
    let opaque_origin = frame_ctx
        .sandbox_flags
        .is_some_and(|flags| !flags.allow_same_origin);
    #[cfg(not(feature = "js"))]
    let opaque_origin = false;
    // Base URL and CSP for subresources (scripts, stylesheets, images, backgrounds).
    let mut warnings = Vec::new();
    let override_base = match &options.base_override {
        Some(base) => Some(document_url.join(base).map_err(RenderError::Url)?),
        None => None,
    };
    let (mut base_url, base_warnings) =
        stylesheets::find_base_url(&document, override_base.as_ref().unwrap_or(&document_url));
    warnings.extend(base_warnings);
    if override_base.is_some() && base_url == document_url {
        base_url = override_base.clone().unwrap_or(document_url.clone());
    }
    let csp = document_csp(document_headers, &document);
    let media_context = megi_css::MediaContext::with_viewport(
        options.viewport.width as f32,
        options.viewport.height as f32,
    );
    let mut script_warnings = Vec::new();
    let script_requested = !frame_ctx.skip_scripts && options.scripting == ScriptingMode::Enabled;
    let script_candidates = if script_requested && cfg!(feature = "js") {
        scripts::discover_scripts(
            &document,
            &mut script_warnings,
            scripts::MAX_DISCOVERED_SCRIPTS,
        )
    } else {
        Vec::new()
    };

    let mut pre_warnings = Vec::new();
    let pre = super::script_pre::run_pre_script_styles(
        &document,
        &base_url,
        &mut loader,
        options,
        &media_context,
        csp.as_ref(),
        shared_css_cache.as_ref(),
        !script_candidates.is_empty(),
        &mut pre_warnings,
    );
    let styles_pre_script = pre.styles_pre_script;
    let styles_fetch = pre.styles_fetch;
    let pre_script_lazy: Option<Arc<dyn scripts::LazyStyleSnapshot>> = pre
        .lazy
        .map(|lazy| lazy as Arc<dyn scripts::LazyStyleSnapshot>);
    let reusable_stylesheets = pre.reusable_stylesheets;
    let cached_post_styles = pre.cached_post_styles;

    let predecoded_media = crate::media::load_media_elements(
        &document,
        &base_url,
        &mut loader,
        options.no_network,
        csp.as_ref(),
        &mut warnings,
    );
    let scripting_start = Instant::now();
    let mut script_load_time = Duration::ZERO;
    let mut probe_time = Duration::ZERO;
    let mut forced_layout_time = Duration::ZERO;
    let mut execute_time = Duration::ZERO;
    let (mut script_bytes, mut scripts_skipped) = (0usize, 0usize);
    let mut scripting_execution: Option<scripts::ScriptExecution> = None;
    #[cfg(feature = "js")]
    let mut media_positions: HashMap<NodeId, f64> = HashMap::new();
    #[cfg(feature = "js")]
    let mut mse_media = megi_js::MseMediaStore::default();
    // Intrinsic image sizes discovered before scripts run, shared with the forced-layout
    // provider: a script that measures an <img> must see the real size on the first render.
    let image_sizes: Arc<Mutex<HashMap<NodeId, (f32, f32)>>> = Arc::new(Mutex::new(HashMap::new()));
    // Canvas 2D surfaces painted by scripts (#1545); inserted into the image store after images load.
    // The map is only meaningful with the `js` feature: without scripts there is no canvas.
    #[cfg(feature = "js")]
    let mut canvas_surfaces: std::collections::HashMap<
        megi_core::NodeId,
        megi_js::canvas::CanvasSurface,
    > = std::collections::HashMap::new();
    if script_requested && !cfg!(feature = "js") {
        warnings.push(
            "scripting was requested but this build has no `js` feature; scripts are ignored"
                .to_owned(),
        );
    }
    #[cfg(feature = "js")]
    if script_requested {
        let image_limits = crate::images::ImageLimits {
            max_images: options.max_images,
            max_inline_svgs: options.max_inline_svgs,
            max_image_bytes: options.max_image_bytes,
            max_total_bytes: options.max_total_image_bytes,
            max_total_decoded_pixels: options.max_total_decoded_pixels,
            max_image_dim: options.max_image_dim,
            device_pixel_ratio: options.device_pixel_ratio,
            load_offscreen_images: options.load_offscreen_images,
        };
        // Scripts and the image probe are independent transfers. Run the probe on its
        // own loader in a scoped thread while the main loader fetches scripts, instead
        // of paying one wave after the other.
        // Probe requests come from the DOM and media queries, not from computed
        // styles; without script candidates there is nothing to overlap with.
        let probe_requests = if script_candidates.is_empty() {
            Vec::new()
        } else {
            crate::images::collect_probe_requests(
                &document,
                &base_url,
                &media_context,
                image_limits,
                csp.as_ref(),
                options.no_network,
            )
        };
        let allow_file_images = document_url.is_file();
        let probe_gate = Arc::new(super::forced_layout::ImageProbeGate::new());
        let probe_handle = if probe_requests.is_empty() {
            drop(probe_gate.finish_guard());
            None
        } else {
            let probe_options = loader.fetch_options().clone();
            let probe_mixed_content = loader.mixed_content_context();
            let gate = Arc::clone(&probe_gate);
            let sizes = Arc::clone(&image_sizes);
            Some(std::thread::spawn(move || {
                // Signal even on panic so a waiting geometry query cannot hang.
                let _finish = gate.finish_guard();
                let outcome = crate::images::probe_requests_with_loader(
                    probe_requests,
                    probe_options,
                    probe_mixed_content,
                    allow_file_images,
                    image_limits,
                );
                sizes
                    .lock()
                    .unwrap_or_else(|poison| poison.into_inner())
                    .extend(outcome.sizes.iter().map(|(&node, &size)| (node, size)));
                outcome
            }))
        };
        let load_started = Instant::now();
        let load_report = if script_candidates.is_empty() {
            scripts::ScriptLoadReport::default()
        } else {
            scripts::load_scripts_with_csp(
                &script_candidates,
                &base_url,
                &mut loader,
                options.scripting_limits,
                options.no_network,
                &mut script_warnings,
                csp.as_ref(),
            )
        };
        script_load_time = load_started.elapsed();
        script_bytes = load_report.script_bytes;
        scripts_skipped = load_report.skipped;
        let mut host_context = scripts::ScriptingHostContext::new(
            None,
            media_context.clone(),
            (options.viewport.width, options.viewport.height),
        );
        host_context.styles_lazy = pre_script_lazy.clone();
        // The real device scale comes from the host (winit in the window path); without
        // it every page sees DPR 1.0 on HiDPI displays.
        host_context.device_pixel_ratio = options.device_pixel_ratio;
        #[cfg(feature = "js")]
        for iframe in document.get_elements_by_tag_name("iframe") {
            let Some(data) = document.try_node(iframe).and_then(|n| n.as_element()) else {
                continue;
            };
            if data.has_attribute("sandbox") {
                continue;
            }
            if let Some(srcdoc) = data.get_attribute("srcdoc") {
                host_context
                    .frame_documents
                    .push((iframe, megi_html::parse_document(&srcdoc, false)));
            }
        }
        #[cfg(feature = "js")]
        {
            let forced_layout_started = Instant::now();
            super::forced_layout::install(
                &mut host_context,
                pre_script_lazy.clone(),
                reusable_stylesheets
                    .as_ref()
                    .map(|(collection, _, _, _)| Arc::clone(collection)),
                (
                    options.viewport.width as f32,
                    options.viewport.height as f32,
                ),
                Arc::clone(&image_sizes),
                Arc::clone(&probe_gate),
            );
            forced_layout_time = forced_layout_started.elapsed();
            host_context.sandbox_flags = frame_ctx.sandbox_flags;
        }
        #[cfg(feature = "js")]
        super::script_timeline::install(super::script_timeline::Context {
            host: &mut host_context,
            options,
            media: &media_context,
            base_url: &base_url,
            csp: csp.as_ref(),
            pre_styles: &pre_script_lazy,
            reusable: &reusable_stylesheets,
            cache: &cached_post_styles,
        });
        host_context.frame_depth = frame_depth;
        host_context.storage = if opaque_origin {
            None
        } else {
            options.storage.clone()
        };
        host_context.cookie_jar = if opaque_origin {
            None
        } else {
            cookie_jar.clone()
        };
        #[cfg(feature = "js")]
        {
            host_context.script_source_cache = options.script_source_cache.clone();
        }
        host_context.enable_workers = options.enable_workers;
        host_context.host_events = options.host_events.clone();
        host_context.host_dom_events = options.host_dom_events.clone();
        host_context.fetch_options = loader.fetch_options().clone();
        host_context.no_network = options.no_network;
        host_context.csp = csp.clone();
        #[cfg(feature = "js")]
        {
            host_context.media_metadata = crate::media::build_media_metadata(&predecoded_media);
            host_context.image_sizes = Some(Arc::clone(&image_sizes));
            host_context.permission_grants = options.permission_grants.clone();
            host_context.performance_profile =
                options.execution_profile == crate::ExecutionProfile::Performance;
        }
        let execute_started = Instant::now();
        let mut execution = scripts::execute_scripts(
            document,
            &document_url,
            load_report.scripts,
            options.scripting_limits,
            &host_context,
            &mut script_warnings,
        );
        execute_time = execute_started.elapsed();
        let probe_outcome = probe_handle
            .map(|handle| handle.join().unwrap_or_default())
            .unwrap_or_default();
        probe_time = probe_outcome.elapsed;
        for (url, resource) in probe_outcome.resources {
            loader.preload_no_cors(&url, resource);
        }
        document = std::mem::take(&mut execution.document);
        #[cfg(feature = "js")]
        {
            canvas_surfaces = std::mem::take(&mut execution.canvas_surfaces);
            media_positions = std::mem::take(&mut execution.media_positions);
            mse_media = std::mem::take(&mut execution.mse_media);
        }
        warnings.extend(script_warnings);
        scripting_execution = Some(execution);
    } else {
        warnings.extend(script_warnings);
    }
    let scripting_time = scripting_start.elapsed();
    if std::env::var_os("MEGI_TRACE_PHASES").is_some() {
        eprintln!(
            "scripting phase: load={script_load_time:?} probe={probe_time:?} \
             forced_layout={forced_layout_time:?} execute={execute_time:?} total={scripting_time:?}"
        );
    }
    #[cfg(feature = "js")]
    let pre_scripted_frames: frames::PreScriptedFrameMap = scripting_execution
        .as_mut()
        .map(|execution| {
            std::mem::take(&mut execution.frame_documents)
                .into_iter()
                .map(|(node, doc, sandbox, url)| (node, (doc, sandbox, url)))
                .collect()
        })
        .unwrap_or_default();
    #[cfg(not(feature = "js"))]
    let pre_scripted_frames = frames::PreScriptedFrameMap::new();
    let (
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
    ) = match scripting_execution {
        Some(execution) => (
            execution.executed,
            scripts_skipped,
            execution.scripts_parsed,
            execution.scripts_reused,
            execution.failed,
            execution.console,
            execution.tasks_ran,
            execution.loop_iterations,
            execution.virtual_time_ms,
            execution.events_dispatched,
            execution.timers_pending,
            execution.event_loop,
            execution.location_actions,
            execution.history_actions,
            execution.notifications,
            execution.print_requested,
            execution.limited,
        ),
        None => (
            scripts_skipped,
            0,
            0,
            0,
            0,
            Vec::new(),
            0,
            0,
            0,
            0,
            0,
            Duration::ZERO,
            Vec::new(),
            Vec::new(),
            Vec::new(),
            false,
            false,
        ),
    };

    Ok((
        ParsedDocumentInput {
            initial_warning,
            document,
            document_url,
            document_headers,
            options,
            loader,
            cookie_jar,
            referrer_policy,
            source_mentions_svg,
            document_bytes,
            charset,
            status,
            content_encoding,
            limit_violations,
            cache,
            shared_http_cache,
            shared_css_cache: shared_css_cache.clone(),
            frame_depth,
            frame_ctx,
            budget,
            fetch_time,
            decode_parse_time,
            total_start,
        },
        ScriptContext {
            warnings,
            base_url,
            csp,
            media_context,
            image_sizes,
            reusable_stylesheets,
            cached_post_styles,
            shared_css_cache,
            pre_warnings,
            transition_from_styles: options.transition_from_styles.clone(),
            pre_script_lazy,
            pre_scripted_frames,
            scripts_executed,
            predecoded_media,
            #[cfg(feature = "js")]
            media_positions,
            #[cfg(feature = "js")]
            mse_media,
            #[cfg(feature = "js")]
            canvas_surfaces,
        },
        ScriptStats {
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
        },
    ))
}
