//! Scripting stage: pre-script styles, script execution and the bounded event loop.
//!
//! The stage body is moved verbatim from `lib.rs`; only the surrounding function
//! signature and the state (un)packing were added to keep the file within size caps.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use megi_core::NodeId;
use megi_css::ComputedStyle;

use super::imports::stylesheet_signature;
use super::state::{
    CachedPostStyles, ParsedDocumentInput, ScriptContext, ScriptStats, SharedPostStylesCache,
    needs_pre_script_finalization, style_dom_signature,
};
use super::styles::{
    StyleSummary, collect_styles_cached, document_csp, finalize_resolved_styles,
    resolve_base_styles_with_state_parallel,
};
use crate::{RenderError, ScriptingMode};
use crate::{frames, scripts, stylesheets, webfonts};

#[allow(unused_variables)] // input fields are threaded unchanged to the next stage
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

    // Pre-script style pass (R96): resolve the author+UA cascade once over the parsed DOM so
    // `window.getComputedStyle` exposes real styles to scripts. The collection is reused by
    // the post-script pass when scripts did not add/remove `<style>`/`<link>` elements;
    // otherwise the post-script pass recollects (script-inserted stylesheets still apply).
    let mut styles_pre_script = Duration::ZERO;
    // Stylesheet acquisition (network/TLS) is charged to its own bucket: a slow origin must
    // not decide whether the engine's own style stage fits the budget.
    let mut styles_fetch = Duration::ZERO;
    let mut pre_script_styles: Option<Arc<HashMap<NodeId, ComputedStyle>>> = None;
    #[cfg(feature = "js")]
    let mut pre_script_pseudos: Option<Arc<megi_css::PseudoStyles>> = None;
    let mut reusable_stylesheets: Option<(
        Arc<megi_css::StyleCollection>,
        StyleSummary,
        Vec<webfonts::LocatedFontFace>,
        u64,
    )> = None;
    let cached_post_styles: SharedPostStylesCache = Arc::new(Mutex::new(None));
    let mut pre_warnings = Vec::new();
    if !script_candidates.is_empty() {
        let pre_start = Instant::now();
        let stylesheet_signature_before = stylesheet_signature(&document);
        let pre_dom_sig = style_dom_signature(&document);
        let collect_started = Instant::now();
        if let Ok(super::imports::AuthorsCollected {
            collection,
            summary,
            fonts,
            fetch_time,
        }) = collect_styles_cached(
            &document,
            &base_url,
            &mut loader,
            options,
            &media_context,
            csp.as_ref(),
            shared_css_cache.as_ref(),
            &mut pre_warnings,
        ) {
            styles_fetch = fetch_time;
            let collect_time = collect_started.elapsed();
            let collection = Arc::new(collection);
            let resolve_started = Instant::now();
            let (base_styles, base_pseudos) = resolve_base_styles_with_state_parallel(
                &document,
                &collection,
                megi_css::StateContext::new(),
                (
                    options.viewport.width as f32,
                    options.viewport.height as f32,
                ),
                options
                    .execution_profile
                    .resolved_threads(options.parallel_threads),
            );
            let resolve_time = resolve_started.elapsed();
            let base_styles_arc = Arc::new(base_styles);
            let base_pseudos_arc = Arc::new(base_pseudos);
            *cached_post_styles.lock().unwrap_or_else(|p| p.into_inner()) =
                Some(CachedPostStyles {
                    stylesheet_sig: stylesheet_signature_before,
                    dom_sig: pre_dom_sig,
                    styles: Arc::clone(&base_styles_arc),
                    pseudo_styles: Arc::clone(&base_pseudos_arc),
                });
            let finalize_started = Instant::now();
            if needs_pre_script_finalization(&document, &collection) {
                let mut finalized = (*base_styles_arc).clone();
                let mut finalized_pseudos = (*base_pseudos_arc).clone();
                finalize_resolved_styles(
                    &document,
                    &collection,
                    &mut finalized,
                    &mut finalized_pseudos,
                    options.time_ms,
                    None,
                );
                pre_script_styles = Some(Arc::new(finalized));
                #[cfg(feature = "js")]
                {
                    pre_script_pseudos = Some(Arc::new(finalized_pseudos));
                }
            } else {
                pre_script_styles = Some(Arc::clone(&base_styles_arc));
                #[cfg(feature = "js")]
                {
                    pre_script_pseudos = Some(Arc::clone(&base_pseudos_arc));
                }
            }
            reusable_stylesheets = Some((collection, summary, fonts, stylesheet_signature_before));
            if std::env::var_os("MEGI_TRACE_PHASES").is_some() {
                eprintln!(
                    "styles pre-script: collect={collect_time:?} resolve={resolve_time:?} \
                     finalize={:?} fetch={styles_fetch:?} total={:?}",
                    finalize_started.elapsed(),
                    pre_start.elapsed()
                );
            }
        }
        styles_pre_script = pre_start.elapsed().saturating_sub(styles_fetch);
    }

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
    if script_requested && cfg!(feature = "js") {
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
        let probe_requests = if pre_script_styles.is_some() {
            crate::images::collect_probe_requests(
                &document,
                &base_url,
                &media_context,
                image_limits,
                csp.as_ref(),
                options.no_network,
            )
        } else {
            Vec::new()
        };
        let probe_options = loader.fetch_options().clone();
        let probe_mixed_content = loader.mixed_content_context();
        let (load_report, wave_load_time, probe_outcome) = std::thread::scope(|scope| {
            let probe_handle = if probe_requests.is_empty() {
                None
            } else {
                Some(scope.spawn(move || {
                    crate::images::probe_requests_with_loader(
                        probe_requests,
                        probe_options,
                        probe_mixed_content,
                        image_limits,
                    )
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
            let load_time = load_started.elapsed();
            let probe = probe_handle.map_or_else(crate::images::ProbeOutcome::default, |handle| {
                handle.join().unwrap_or_default()
            });
            (load_report, load_time, probe)
        });
        script_load_time = wave_load_time;
        let crate::images::ProbeOutcome {
            sizes: probed_sizes,
            resources: probed_resources,
            elapsed: probed_elapsed,
        } = probe_outcome;
        probe_time = probed_elapsed;
        for (url, resource) in probed_resources {
            loader.preload_no_cors(&url, resource);
        }
        script_bytes = load_report.script_bytes;
        scripts_skipped = load_report.skipped;
        let mut host_context = scripts::ScriptingHostContext::new(
            pre_script_styles.clone(),
            media_context.clone(),
            (options.viewport.width, options.viewport.height),
        );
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
                    .push((iframe, megi_html::parse_document(srcdoc, false)));
            }
        }
        #[cfg(feature = "js")]
        {
            if let Some(styles) = pre_script_styles.clone() {
                image_sizes
                    .lock()
                    .unwrap_or_else(|poison| poison.into_inner())
                    .extend(probed_sizes);
                let forced_layout_started = Instant::now();
                super::forced_layout::install(
                    &mut host_context,
                    styles,
                    pre_script_pseudos.clone(),
                    reusable_stylesheets
                        .as_ref()
                        .map(|(collection, _, _, _)| Arc::clone(collection)),
                    (
                        options.viewport.width as f32,
                        options.viewport.height as f32,
                    ),
                    Arc::clone(&image_sizes),
                );
                forced_layout_time = forced_layout_started.elapsed();
            }
            host_context.sandbox_flags = frame_ctx.sandbox_flags;
        }
        #[cfg(feature = "js")]
        super::script_timeline::install(super::script_timeline::Context {
            host: &mut host_context,
            options,
            media: &media_context,
            base_url: &base_url,
            csp: csp.as_ref(),
            pre_styles: &pre_script_styles,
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
            transition_from_styles: options
                .transition_from_styles
                .clone()
                .or_else(|| pre_script_styles.clone()),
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
