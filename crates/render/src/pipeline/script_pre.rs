//! Pre-script style pass for the scripting stage (R96): resolve the
//! author+UA cascade once over the parsed DOM so `window.getComputedStyle`
//! exposes real styles to scripts. Split from `pipeline/script` for the
//! per-file size cap.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use megi_core::{Document, NodeId};
use megi_css::ComputedStyle;
use megi_net::{ResourceLoader, Url};

use super::imports::stylesheet_signature;
use super::state::{
    CachedPostStyles, SharedPostStylesCache, needs_pre_script_finalization, style_dom_signature,
};
use super::styles::{
    StyleSummary, collect_styles_cached, finalize_resolved_styles,
    resolve_base_styles_with_state_parallel,
};
use crate::cache::SharedCssCache;
use crate::{RenderOptions, webfonts};

/// Outputs of the pre-script style pass.
pub(super) struct PreScriptStyles {
    pub styles: Option<Arc<HashMap<NodeId, ComputedStyle>>>,
    #[cfg(feature = "js")]
    pub pseudos: Option<Arc<megi_css::PseudoStyles>>,
    pub reusable_stylesheets: Option<(
        Arc<megi_css::StyleCollection>,
        StyleSummary,
        Vec<webfonts::LocatedFontFace>,
        u64,
    )>,
    pub styles_fetch: Duration,
    pub styles_pre_script: Duration,
    pub cached_post_styles: SharedPostStylesCache,
}

/// Runs the pre-script style pass when there are script candidates.
#[allow(clippy::too_many_arguments)]
pub(super) fn run_pre_script_styles(
    document: &Document,
    base_url: &Url,
    loader: &mut ResourceLoader,
    options: &RenderOptions,
    media_context: &megi_css::MediaContext,
    csp: Option<&megi_net::csp::ContentSecurityPolicy>,
    shared_css_cache: Option<&SharedCssCache>,
    has_candidates: bool,
    pre_warnings: &mut Vec<String>,
) -> PreScriptStyles {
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
    if has_candidates {
        let pre_start = Instant::now();
        let stylesheet_signature_before = stylesheet_signature(document);
        let pre_dom_sig = style_dom_signature(document);
        let collect_started = Instant::now();
        if let Ok(super::imports::AuthorsCollected {
            collection,
            summary,
            fonts,
            fetch_time,
        }) = collect_styles_cached(
            document,
            base_url,
            loader,
            options,
            media_context,
            csp,
            shared_css_cache,
            pre_warnings,
        ) {
            styles_fetch = fetch_time;
            let collect_time = collect_started.elapsed();
            let collection = Arc::new(collection);
            let resolve_started = Instant::now();
            let (base_styles, base_pseudos) = resolve_base_styles_with_state_parallel(
                document,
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
            if needs_pre_script_finalization(document, &collection) {
                let mut finalized = (*base_styles_arc).clone();
                let mut finalized_pseudos = (*base_pseudos_arc).clone();
                finalize_resolved_styles(
                    document,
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
    PreScriptStyles {
        styles: pre_script_styles,
        #[cfg(feature = "js")]
        pseudos: pre_script_pseudos,
        reusable_stylesheets,
        styles_fetch,
        styles_pre_script,
        cached_post_styles,
    }
}
