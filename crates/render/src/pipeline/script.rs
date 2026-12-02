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
#[cfg(feature = "js")]
use super::styles::collect_layout_rects;
use super::styles::{
    StyleSummary, collect_styles, document_csp, finalize_resolved_styles,
    resolve_base_styles_with_state,
};
use crate::{RenderError, ScriptingMode};
use crate::{frames, scripts, stylesheets, webfonts};

#[allow(unused_variables)] // input fields are threaded unchanged to the next stage
/// How many times a script phase may rebuild the layout for a `getBoundingClientRect`-style
/// question. Each pass is a full cascade plus layout; the cap keeps a measurement loop (or a
/// pathological resize handler) from turning scripting into an unbounded layout thrash, while
/// staying far above what real libraries need (DataTables measures once per table).
const MAX_FORCED_LAYOUT_PASSES: usize = 32;

/// One forced-layout pass: the tree signature it was computed from plus every rect in it.
type ForcedLayoutSnapshot = (u128, HashMap<NodeId, megi_js::host::LayoutRect>);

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

    // Base URL for every relative subresource (scripts, stylesheets, images, backgrounds).
    // `<base href>` (or `--base`) sets the URL used for every relative resource.
    let mut warnings = Vec::new();
    let override_base = match &options.base_override {
        Some(base) => Some(document_url.join(base).map_err(RenderError::Url)?),
        None => None,
    };
    let (mut base_url, base_warnings) =
        stylesheets::find_base_url(&document, override_base.as_ref().unwrap_or(&document_url));
    warnings.extend(base_warnings);
    if override_base.is_some() && base_url == document_url {
        // `--base` should win over a missing `<base>`; keep the explicit value.
        base_url = override_base.clone().unwrap_or(document_url.clone());
    }
    let csp = document_csp(document_headers, &document);

    // Media context shared by the stylesheet cascade, the pre-script style snapshot and
    // the script `matchMedia`/viewport providers (same viewport as layout).
    let media_context = megi_css::MediaContext::with_viewport(
        options.viewport.width as f32,
        options.viewport.height as f32,
    );

    // Discover the page's classic scripts early (cheap DOM walk): the pre-script style
    // snapshot is only computed for pages that will actually run scripts. Discovery
    // warnings are collected once and merged with the scripting stage warnings.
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
        if let Ok(super::imports::AuthorsCollected {
            collection,
            summary,
            fonts,
            fetch_time,
        }) = collect_styles(
            &document,
            &base_url,
            &mut loader,
            options,
            &media_context,
            csp.as_ref(),
            &mut pre_warnings,
        ) {
            styles_fetch = fetch_time;
            let collection = Arc::new(collection);
            let (base_styles, base_pseudos) = resolve_base_styles_with_state(
                &document,
                &collection,
                megi_css::StateContext::new(),
                (
                    options.viewport.width as f32,
                    options.viewport.height as f32,
                ),
            );
            let base_styles_arc = Arc::new(base_styles);
            let base_pseudos_arc = Arc::new(base_pseudos);
            *cached_post_styles.lock().unwrap_or_else(|p| p.into_inner()) =
                Some(CachedPostStyles {
                    stylesheet_sig: stylesheet_signature_before,
                    dom_sig: pre_dom_sig,
                    styles: Arc::clone(&base_styles_arc),
                    pseudo_styles: Arc::clone(&base_pseudos_arc),
                });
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
    let mut script_bytes = 0usize;
    let mut scripting_execution: Option<scripts::ScriptExecution> = None;
    #[cfg(feature = "js")]
    let mut media_positions: HashMap<NodeId, f64> = HashMap::new();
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
        script_bytes = load_report.script_bytes;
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
                let pre_pseudos = pre_script_pseudos.clone();
                let cascade_collection = reusable_stylesheets
                    .as_ref()
                    .map(|(collection, _, _, _)| Arc::clone(collection));
                let pre_layout_viewport = megi_layout::Rect::new(
                    0.0,
                    0.0,
                    options.viewport.width as f32,
                    options.viewport.height as f32,
                );
                // Copied out of `options`: the provider is `'static`, so it cannot borrow the
                // render options.
                let forced_viewport = (
                    options.viewport.width as f32,
                    options.viewport.height as f32,
                );
                let forced_styles = Arc::clone(&styles);
                let forced_pseudos = pre_pseudos.clone();
                // Forced layout: a script that inserts a node and measures it in the same
                // task must see that node (DataTables computes its column widths exactly
                // that way). The snapshot is recomputed whenever the tree changed and is
                // cached per signature, so a measurement burst costs one pass.
                let cache: Arc<std::sync::Mutex<Option<ForcedLayoutSnapshot>>> =
                    Arc::new(std::sync::Mutex::new(None));
                let budget = Arc::new(std::sync::atomic::AtomicUsize::new(
                    MAX_FORCED_LAYOUT_PASSES,
                ));
                host_context.layout_lookup =
                    Some(Arc::new(move |document: &megi_core::Document, node_id| {
                        let signature = style_dom_signature(document);
                        let mut slot = cache.lock().unwrap_or_else(|poison| poison.into_inner());
                        if let Some((cached, rects)) = slot.as_ref()
                            && *cached == signature
                        {
                            return rects.get(&node_id).copied();
                        }
                        let remaining = budget.load(std::sync::atomic::Ordering::Relaxed);
                        let mut rects = HashMap::new();
                        let layout_root = match cascade_collection.as_ref() {
                            Some(collection) if remaining > 0 => {
                                budget.store(remaining - 1, std::sync::atomic::Ordering::Relaxed);
                                let (fresh, fresh_pseudos) = resolve_base_styles_with_state(
                                    document,
                                    collection,
                                    megi_css::StateContext::new(),
                                    forced_viewport,
                                );
                                super::styles::layout_snapshot(
                                    document,
                                    &fresh,
                                    &fresh_pseudos,
                                    pre_layout_viewport,
                                )
                            }
                            _ => {
                                let empty_pseudos = megi_css::PseudoStyles::new();
                                let pseudos_ref =
                                    forced_pseudos.as_deref().unwrap_or(&empty_pseudos);
                                super::styles::layout_snapshot(
                                    document,
                                    &forced_styles,
                                    pseudos_ref,
                                    pre_layout_viewport,
                                )
                            }
                        };
                        if let Some(layout_root) = layout_root {
                            collect_layout_rects(&layout_root, &mut rects);
                        }
                        let answer = rects.get(&node_id).copied();
                        *slot = Some((signature, rects));
                        answer
                    }));
            }
            host_context.sandbox_flags = frame_ctx.sandbox_flags;
        }
        #[cfg(feature = "js")]
        {
            host_context.animation_time_ms = options.time_ms;
            let transition_from = options
                .transition_from_styles
                .clone()
                .or_else(|| pre_script_styles.clone());
            let timeline_media = media_context.clone();
            let timeline_base = base_url.clone();
            let timeline_csp = csp.clone();
            let timeline_viewport = (
                options.viewport.width as f32,
                options.viewport.height as f32,
            );
            let pre_collection = reusable_stylesheets
                .as_ref()
                .map(|(collection, _, _, _)| Arc::clone(collection));
            let pre_sheet_sig = reusable_stylesheets
                .as_ref()
                .map(|(_, _, _, sig)| *sig)
                .unwrap_or(0);
            let external_sheets = reusable_stylesheets
                .as_ref()
                .map(|(_, summary, _, _)| summary.external_sheets.clone())
                .unwrap_or_default();
            let timeline_cache = Arc::clone(&cached_post_styles);
            host_context.timeline_events_provider = Some(Arc::new(
                move |post_doc: &megi_core::Document, elapsed_ms: f32| {
                    super::state::collect_timeline_events(
                        post_doc,
                        elapsed_ms,
                        &timeline_base,
                        &timeline_media,
                        timeline_csp.as_ref(),
                        pre_collection.as_ref(),
                        pre_sheet_sig,
                        &external_sheets,
                        transition_from.as_ref(),
                        timeline_viewport,
                        &timeline_cache,
                    )
                },
            ));
        }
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
        let mut execution = scripts::execute_scripts(
            document,
            &document_url,
            load_report.scripts,
            options.scripting_limits,
            &host_context,
            &mut script_warnings,
        );
        document = std::mem::take(&mut execution.document);
        #[cfg(feature = "js")]
        {
            canvas_surfaces = std::mem::take(&mut execution.canvas_surfaces);
            media_positions = std::mem::take(&mut execution.media_positions);
        }
        warnings.extend(script_warnings);
        scripting_execution = Some(execution);
    } else {
        warnings.extend(script_warnings);
    }
    let scripting_time = scripting_start.elapsed();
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
            reusable_stylesheets,
            cached_post_styles,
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
            canvas_surfaces,
        },
        ScriptStats {
            styles_pre_script,
            styles_fetch,
            script_bytes,
            scripting_time,
            scripts_executed,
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
