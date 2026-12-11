//! Resource stage: styles, web fonts, images, frames and CSS backgrounds.
//!
//! The stage body is moved verbatim from `lib.rs`; only the surrounding function
//! signature and the state (un)packing were added to keep the file within size caps.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Instant;

use megi_core::NodeId;

use super::imports::stylesheet_signature;
use super::state::{ParsedDocumentInput, ResourceStageOutput, ScriptContext, style_dom_signature};
use super::styles::{collect_styles_cached, finalize_resolved_styles};
use crate::RenderError;
use crate::images::ImageLimits;
use crate::{backgrounds, frames, images, inline_svg, webfonts};

/// Image references above which the provisional geometry pass is skipped.
///
/// A layout of thousands of unknown-size replaced boxes (the HTML 300x150 default)
/// is dominated by block/table flow and can cost seconds before the first image is
/// fetched. The image stage already has a documented document-order fallback when
/// no geometry is available; use it above this bound so render latency stays bounded.
const MAX_PROVISIONAL_IMAGE_REFERENCES: usize = 4096;

#[allow(unused_variables)] // input fields are threaded unchanged to the next stage
pub(crate) fn run_resource_stage<'a>(
    input: ParsedDocumentInput<'a>,
    script: ScriptContext,
) -> Result<(ParsedDocumentInput<'a>, ResourceStageOutput), RenderError> {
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
        shared_css_cache: _shared_css_cache,
        frame_depth,
        frame_ctx,
        budget,
        fetch_time,
        decode_parse_time,
        total_start,
    } = input;
    let ScriptContext {
        mut warnings,
        base_url,
        csp,
        media_context,
        image_sizes,
        reusable_stylesheets,
        cached_post_styles,
        shared_css_cache,
        mut pre_warnings,
        transition_from_styles,
        pre_script_lazy,
        pre_scripted_frames,
        scripts_executed,
        #[cfg_attr(not(feature = "js"), allow(unused_mut))]
        mut predecoded_media,
        #[cfg(feature = "js")]
        media_positions,
        #[cfg(feature = "js")]
        mse_media,
        #[cfg(feature = "js")]
        canvas_surfaces,
    } = script;

    // Marks the memory the fetched document already holds before any resource is decoded;
    // the pair of traces separates document+DOM from stylesheets, fonts and images.
    super::final_stage::trace_phase("document");

    // Build the cascade pool before serializing inline SVGs: it already contains `<link>`
    // stylesheets, `@import`s and custom properties, which the `currentColor` pass consumes
    // (CSS Color 4 §5, CSS Variables 1 §3). Style warnings are buffered so the original order
    // (inline-SVG warnings first) is preserved.
    let styles_start = Instant::now();
    let mut style_warnings = Vec::new();
    let post_sheet_sig = stylesheet_signature(&document);
    let (stylesheet_collection, style_summary, font_faces) = match reusable_stylesheets {
        Some((collection, summary, fonts, stylesheet_signature_before))
            if post_sheet_sig == stylesheet_signature_before =>
        {
            style_warnings.extend(pre_warnings);
            (collection, summary, fonts)
        }
        _ => {
            style_warnings.append(&mut pre_warnings);
            let super::imports::AuthorsCollected {
                collection,
                summary,
                fonts,
                ..
            } = collect_styles_cached(
                &document,
                &base_url,
                &mut loader,
                options,
                &media_context.clone(),
                csp.as_ref(),
                shared_css_cache.as_ref(),
                &mut style_warnings,
            )?;
            (Arc::new(collection), summary, fonts)
        }
    };
    let collect_done = Instant::now();

    // Inline `<svg>` elements become synthetic `<img>` data URLs after scripts (so DOM
    // mutations are honored) and before style resolution/layout; the existing SVG image
    // pipeline then supplies intrinsic size, caps and warnings.
    // Render-glue fast path: with no executed scripts the DOM is exactly what the parser
    // produced, so an inline <svg> can only exist if the source markup contains "<svg".
    // Skipping the full 30k-node scan is output-identical (bench document: no scripts/svg).
    // Take the pre-script style cache before the inline-SVG pass. Replacing one
    // `<svg>` with a synthetic `<img>` changes the DOM signature, which used to
    // invalidate every pre-script style and force a second full cascade. The styles
    // are still valid for every untouched node: only the synthetic elements (and
    // whatever the invalidation map says a tag change can restyle) need resolving.
    let cached_entry = cached_post_styles
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .take();
    // Only pay the whole-tree signature when a pre-script snapshot exists to compare.
    let pre_inline_sig = if cached_entry.is_some() || pre_script_lazy.is_some() {
        Some(style_dom_signature(&document))
    } else {
        None
    };
    let cache_matches_snapshot = cached_entry.as_ref().is_some_and(|entry| {
        entry.stylesheet_sig == post_sheet_sig
            && pre_inline_sig.is_some_and(|sig| entry.dom_sig == sig)
    });
    // Scripts that leave the document untouched make the pre-script styles identical
    // to the final ones: neither the post-script reuse nor the transition baseline
    // needs the snapshot, so it stays unresolved.
    let dom_unchanged = pre_script_lazy
        .as_ref()
        .is_some_and(|lazy| pre_inline_sig.is_some_and(|sig| lazy.snapshot_dom_signature() == sig));
    let shadow_dirty = document.has_shadow_roots();
    // The pre-script cascade is the transition baseline only for a document scripts
    // actually mutated, and only when the page can run a transition at all.
    let needs_pre_script_baseline =
        transition_from_styles.is_none() && pre_script_lazy.is_some() && !dom_unchanged && {
            let (_, inline_transition) = super::state::has_inline_timeline_hints(&document);
            stylesheet_collection.may_have_transitions() || inline_transition
        };
    let transition_baseline: Option<Arc<HashMap<NodeId, megi_css::ComputedStyle>>> =
        transition_from_styles.clone().or_else(|| {
            if needs_pre_script_baseline {
                pre_script_lazy.as_ref().map(|lazy| lazy.styles())
            } else {
                None
            }
        });

    // Inline `<svg>` elements become synthetic `<img>` data URLs after scripts (so DOM
    // mutations are honored) and before style resolution/layout; the existing SVG image
    // pipeline then supplies intrinsic size, caps and warnings.
    // Render-glue fast path: with no executed scripts the DOM is exactly what the parser
    // produced, so an inline <svg> can only exist if the source markup contains "<svg".
    // Skipping the full 30k-node scan is output-identical (bench document: no scripts/svg).
    let inline_svg_report = if scripts_executed == 0 && !source_mentions_svg {
        inline_svg::InlineSvgReport::default()
    } else {
        // Inline SVGs have their own budget; synthetic replacements do not consume the real
        // image budget (`max_images`), so they cannot starve page images (#2250).
        inline_svg::replace_inline_svgs(
            &mut document,
            options.max_inline_svgs,
            Some(&stylesheet_collection),
        )
    };
    warnings.extend(inline_svg_report.warnings.iter().cloned());
    warnings.extend(style_warnings);
    let inline_done = Instant::now();
    // WHATWG DOM §4.8.6: shadow trees attached by scripts become regular
    // children so the style/layout/paint passes below see them. No-op unless
    // the document actually hosts a shadow root.
    let _ = crate::shadow_compose::flatten_shadow_trees(&mut document);
    let post_dom_sig = style_dom_signature(&document);

    let cache_unchanged = cached_entry.as_ref().is_some_and(|entry| {
        entry.stylesheet_sig == post_sheet_sig && entry.dom_sig == post_dom_sig
    });
    let cache_restyle = !cache_unchanged
        && cache_matches_snapshot
        && !shadow_dirty
        && !inline_svg_report.replaced_elements.is_empty();
    if std::env::var_os("MEGI_TRACE_PHASES").is_some() {
        eprintln!(
            "styles cache: unchanged={cache_unchanged} restyle={cache_restyle} replaced={} \
             dom_unchanged={dom_unchanged} baseline={}",
            inline_svg_report.replaced_elements.len(),
            transition_baseline.is_some()
        );
    }
    let viewport = (
        options.viewport.width as f32,
        options.viewport.height as f32,
    );
    let full_resolve = || {
        super::styles::resolve_styles_with_state_and_transitions(
            &document,
            &stylesheet_collection,
            megi_css::StateContext::new(),
            options.time_ms,
            viewport,
            transition_baseline.as_deref(),
            options
                .execution_profile
                .resolved_threads(options.parallel_threads),
        )
    };
    let (styles, pseudo_styles) = if let Some(cached) = cached_entry {
        if cache_unchanged {
            let mut styles = Arc::try_unwrap(cached.styles).unwrap_or_else(|a| (*a).clone());
            let mut pseudo_styles =
                Arc::try_unwrap(cached.pseudo_styles).unwrap_or_else(|a| (*a).clone());
            finalize_resolved_styles(
                &document,
                &stylesheet_collection,
                &mut styles,
                &mut pseudo_styles,
                options.time_ms,
                transition_baseline.as_deref(),
            );
            (styles, pseudo_styles)
        } else if cache_restyle {
            let mut styles = Arc::try_unwrap(cached.styles).unwrap_or_else(|a| (*a).clone());
            let mut pseudo_styles =
                Arc::try_unwrap(cached.pseudo_styles).unwrap_or_else(|a| (*a).clone());
            let mut damage = megi_css::RestyleDamage::default();
            for (node, attribute_names) in &inline_svg_report.replaced_elements {
                damage.element_replaced(
                    &stylesheet_collection,
                    *node,
                    "svg",
                    "img",
                    attribute_names,
                );
            }
            let stats = megi_css::restyle_document(
                &document,
                &stylesheet_collection,
                &mut styles,
                &mut pseudo_styles,
                &damage,
            );
            // The replaced `<svg>` subtree was detached; `restyle_document` keeps
            // old entries for detached nodes harmless, but finalize/layout walk the
            // map and must not see stale handles.
            styles.retain(|node, _| document.try_node(*node).is_some());
            if std::env::var_os("MEGI_TRACE_PHASES").is_some() {
                eprintln!(
                    "styles restyle: roots={} restyled={} changed={}",
                    stats.dirty_roots, stats.restyled, stats.changed
                );
            }
            finalize_resolved_styles(
                &document,
                &stylesheet_collection,
                &mut styles,
                &mut pseudo_styles,
                options.time_ms,
                transition_baseline.as_deref(),
            );
            (styles, pseudo_styles)
        } else {
            full_resolve()
        }
    } else {
        full_resolve()
    };
    let resolve_done = Instant::now();
    let styles_time = styles_start.elapsed();
    if std::env::var_os("MEGI_TRACE_PHASES").is_some() {
        eprintln!(
            "styles final: collection={:?} inline_svg={:?} resolve={:?} total={styles_time:?}",
            collect_done.duration_since(styles_start),
            inline_done.duration_since(collect_done),
            resolve_done.duration_since(inline_done),
        );
    }

    super::final_stage::trace_phase("styles");
    let fonts_start = Instant::now();
    let loaded_webfonts = webfonts::load_webfonts_for_document(
        &document,
        &styles,
        &font_faces,
        &mut loader,
        options.no_network,
        webfonts::WebFontLimits {
            max_web_fonts: options.max_web_fonts,
            max_web_font_bytes: options.max_web_font_bytes,
            max_total_web_font_bytes: options.max_total_web_font_bytes,
        },
        csp.as_ref().map(|policy| (policy, &base_url)),
        options.system_fonts,
        &mut warnings,
    );
    let fonts_time = fonts_start.elapsed();
    // The font database is not `Clone` and the measurer owns it, so it is built exactly once
    // here and shared by the provisional layout (image-budget ranking) and the final layout.
    let webfonts::LoadedWebFonts {
        database: font_database,
        loaded: fonts_loaded,
        failed: fonts_failed,
        skipped: fonts_skipped,
        bytes: font_bytes,
    } = loaded_webfonts;
    let measurer = megi_layout::FontTextMeasurer::from_database(font_database);

    super::final_stage::trace_phase("fonts");
    let images_start = Instant::now();
    // Spending the image budget by visibility needs the geometry of every `<img>`, which only
    // exists after layout. When the budget is going to drop something, lay the document out
    // once with the intrinsic sizes still unknown (`replaced_sizes: None`) and rank the
    // candidates by their distance to the viewport; a page that fits its budget pays nothing.
    let viewport = megi_layout::Rect::new(
        0.0,
        0.0,
        options.viewport.width as f32,
        options.viewport.height as f32,
    );
    let image_bound = images::image_reference_bound(&document);
    // Two reasons to pay for the geometry pass: the `max_images` ranking (only when a budget
    // is actually exhausted) and the viewport band, which needs the box of every reference to
    // prove which ones the reader cannot reach. The band is the default, so any page with an
    // image pays this layout once — it is bounded by the document it was already styling, and
    // it is measured inside `timings.images` together with the wave it feeds.
    let banded_references = !options.load_offscreen_images && image_bound.total() > 0;
    let geometry_too_expensive = image_bound.total() > MAX_PROVISIONAL_IMAGE_REFERENCES;
    if std::env::var_os("MEGI_TRACE_PHASES").is_some() {
        eprintln!(
            "images phase: refs={} geometry_pass={}",
            image_bound.total(),
            !geometry_too_expensive
        );
    }
    let provisional_started = Instant::now();
    let provisional_layout = if !geometry_too_expensive
        && (banded_references
            || image_bound.needs_geometry(options.max_images, options.max_inline_svgs))
    {
        megi_layout::layout_document_with_measurer_and_pseudos(
            &document,
            &styles,
            &pseudo_styles,
            viewport,
            &measurer,
            None,
        )
    } else {
        None
    };
    let provisional_time = provisional_started.elapsed();
    let load_images_started = Instant::now();
    // The canvas blit loop (js feature) mutates this; harmless in a JS-free build.
    #[cfg_attr(not(feature = "js"), allow(unused_mut))]
    let mut loaded_images = images::load_images_with_context(
        &document,
        &base_url,
        &mut loader,
        options.no_network,
        &media_context,
        provisional_layout.as_ref(),
        viewport,
        ImageLimits {
            max_images: options.max_images,
            max_inline_svgs: options.max_inline_svgs,
            max_image_bytes: options.max_image_bytes,
            max_total_bytes: options.max_total_image_bytes,
            max_total_decoded_pixels: options.max_total_decoded_pixels,
            max_image_dim: options.max_image_dim,
            device_pixel_ratio: options.device_pixel_ratio,
            load_offscreen_images: options.load_offscreen_images,
        },
        csp.as_ref(),
        &mut warnings,
        // SVG images (inline replacements included) render their `<text>` with the same
        // page database as HTML text: bundled faces plus @font-face webfonts (#2314).
        Some(measurer.database()),
    );
    // The provisional box tree is only needed to rank; the final layout rebuilds it.
    drop(provisional_layout);
    if std::env::var_os("MEGI_TRACE_PHASES").is_some() {
        eprintln!(
            "images phase: provisional={provisional_time:?} load={:?} total={:?} bound={}",
            load_images_started.elapsed(),
            images_start.elapsed(),
            image_bound.total()
        );
    }
    let images_time = images_start.elapsed();

    // Blit script-painted canvas surfaces into the replaced-element image store (#1545). They
    // are keyed by `<canvas>` NodeId, so the painter's existing replaced-element path draws them.
    #[cfg(feature = "js")]
    {
        for (node, surface) in canvas_surfaces {
            if let Ok(rgba) =
                megi_image::RgbaImage::new(surface.width, surface.height, surface.pixels)
            {
                let size = (surface.width as f32, surface.height as f32);
                loaded_images.store.insert(node, std::sync::Arc::new(rgba));
                loaded_images.sizes.insert(node, size);
            }
        }
    }
    #[cfg(feature = "js")]
    crate::media_mse::merge_mse_media(&mse_media, &mut predecoded_media);
    #[cfg(not(feature = "js"))]
    let media_positions = std::collections::HashMap::new();
    crate::media::composite_media_elements(
        &document,
        &predecoded_media,
        &media_positions,
        &base_url,
        &mut loader,
        options.no_network,
        csp.as_ref(),
        &mut loaded_images,
        &mut warnings,
    );

    // Nested browsing contexts (#1544): render each <iframe>'s document into its own viewport
    // and blit it as a replaced element. Depth/count caps keep self-referential trees bounded.
    for frame in frames::collect_frames_with_context(
        &document,
        &base_url,
        options,
        &styles,
        csp.as_ref(),
        &pre_scripted_frames,
        frame_depth,
        &mut warnings,
        budget,
    )? {
        loaded_images
            .store
            .insert(frame.node, std::sync::Arc::new(frame.image));
        loaded_images.sizes.insert(frame.node, frame.size);
    }

    // Keep any later forced-layout pass in sync with the authoritative decoded sizes
    // (SVG replacements and iframes included), not just the pre-script probe.
    image_sizes
        .lock()
        .unwrap_or_else(|poison| poison.into_inner())
        .extend(
            loaded_images
                .sizes
                .iter()
                .map(|(&node, &size)| (node, size)),
        );

    super::final_stage::trace_phase("images");
    let backgrounds_start = Instant::now();
    let remaining_decoded_pixels = options
        .max_total_decoded_pixels
        .saturating_sub(loaded_images.decoded_pixels);
    let loaded_backgrounds = backgrounds::load_backgrounds_with_pseudos(
        &document,
        &styles,
        &pseudo_styles,
        &base_url,
        &mut loader,
        options.no_network,
        csp.as_ref(),
        backgrounds::BackgroundLimits {
            max_backgrounds: options.max_backgrounds,
            max_background_bytes: options.max_background_bytes,
            max_total_bytes: options.max_total_background_bytes,
            max_total_decoded_pixels: remaining_decoded_pixels,
            max_image_dim: options.max_image_dim,
        },
        &mut warnings,
        Some(measurer.database()),
    );
    let backgrounds_time = backgrounds_start.elapsed();

    #[allow(unused_mut)]
    let mut video_tracks = crate::media_mse::collect_predecoded_tracks(&predecoded_media);
    #[cfg(feature = "js")]
    crate::media_mse::merge_mse_tracks(&mut video_tracks, &mse_media);

    if let Some(warning) = initial_warning {
        warnings.push(warning);
    }
    Ok((
        ParsedDocumentInput {
            initial_warning: None,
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
            shared_css_cache,
            frame_depth,
            frame_ctx,
            budget,
            fetch_time,
            decode_parse_time,
            total_start,
        },
        ResourceStageOutput {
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
            video_tracks,
        },
    ))
}
