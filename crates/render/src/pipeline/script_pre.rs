//! Pre-script style collection for the scripting stage (R96).
//!
//! The author+UA cascade is **not** resolved before scripts run: a large document
//! pays hundreds of milliseconds for it, and scripts usually never read styles or
//! geometry. The stylesheet collection is still built eagerly (the final pass needs
//! it), while [`LazyPreScriptStyles`] resolves the cascade on the first
//! `getComputedStyle`/geometry/timeline query. The snapshot runs on a clone of the
//! pre-script document, so a delayed query observes exactly what the old eager pass
//! did. When the resource stage proves the document did not change, the snapshot is
//! never materialized at all.
//!
//! Split from `pipeline/script` for the per-file size cap.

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

/// Pre-script cascade resolved on the first styles/geometry query.
pub(super) struct LazyPreScriptStyles {
    /// Snapshot of the document taken before scripts ran (NodeIds stay valid in
    /// the live document because cloning preserves ids).
    document: Document,
    collection: Arc<megi_css::StyleCollection>,
    viewport: (f32, f32),
    threads: usize,
    time_ms: f64,
    /// Signatures of the snapshot for cache matching and the post-script seed.
    stylesheet_sig: u64,
    dom_sig: u128,
    cached_post_styles: SharedPostStylesCache,
    resolved: Mutex<Option<ResolvedPreScriptStyles>>,
}

struct ResolvedPreScriptStyles {
    styles: Arc<HashMap<NodeId, ComputedStyle>>,
    pseudos: Arc<megi_css::PseudoStyles>,
}

impl LazyPreScriptStyles {
    /// Resolves the cascade once; later callers share the same maps.
    #[allow(clippy::type_complexity)]
    fn resolve(
        &self,
    ) -> (
        Arc<HashMap<NodeId, ComputedStyle>>,
        Arc<megi_css::PseudoStyles>,
    ) {
        let mut slot = self
            .resolved
            .lock()
            .unwrap_or_else(|poison| poison.into_inner());
        if let Some(resolved) = slot.as_ref() {
            return (Arc::clone(&resolved.styles), Arc::clone(&resolved.pseudos));
        }
        let started = Instant::now();
        let (mut styles, mut pseudos) = resolve_base_styles_with_state_parallel(
            &self.document,
            &self.collection,
            megi_css::StateContext::new(),
            self.viewport,
            self.threads,
        );
        let resolve_time = started.elapsed();
        let finalize_started = Instant::now();
        if needs_pre_script_finalization(&self.document, &self.collection) {
            finalize_resolved_styles(
                &self.document,
                &self.collection,
                &mut styles,
                &mut pseudos,
                self.time_ms,
                None,
            );
        }
        let styles = Arc::new(styles);
        let pseudos = Arc::new(pseudos);
        *self
            .cached_post_styles
            .lock()
            .unwrap_or_else(|poison| poison.into_inner()) = Some(CachedPostStyles {
            stylesheet_sig: self.stylesheet_sig,
            dom_sig: self.dom_sig,
            styles: Arc::clone(&styles),
            pseudo_styles: Arc::clone(&pseudos),
        });
        if std::env::var_os("MEGI_TRACE_PHASES").is_some() {
            eprintln!(
                "styles pre-script lazy: resolve={resolve_time:?} finalize={:?} total={:?}",
                finalize_started.elapsed(),
                started.elapsed()
            );
        }
        *slot = Some(ResolvedPreScriptStyles {
            styles: Arc::clone(&styles),
            pseudos: Arc::clone(&pseudos),
        });
        (styles, pseudos)
    }
}

impl crate::scripts::LazyStyleSnapshot for LazyPreScriptStyles {
    fn styles(&self) -> Arc<HashMap<NodeId, ComputedStyle>> {
        self.resolve().0
    }

    fn pseudos(&self) -> Arc<megi_css::PseudoStyles> {
        self.resolve().1
    }

    fn snapshot_dom_signature(&self) -> u128 {
        self.dom_sig
    }
}

/// Outputs of the pre-script style pass.
pub(super) struct PreScriptStyles {
    pub lazy: Option<Arc<LazyPreScriptStyles>>,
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

/// Collects stylesheets before scripting; the cascade itself is deferred.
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
    let mut styles_pre_script = Duration::ZERO;
    // Stylesheet acquisition (network/TLS) is charged to its own bucket: a slow origin must
    // not decide whether the engine's own style stage fits the budget.
    let mut styles_fetch = Duration::ZERO;
    let mut lazy: Option<Arc<LazyPreScriptStyles>> = None;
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
            lazy = Some(Arc::new(LazyPreScriptStyles {
                document: document.clone(),
                collection: Arc::clone(&collection),
                viewport: (
                    options.viewport.width as f32,
                    options.viewport.height as f32,
                ),
                threads: options
                    .execution_profile
                    .resolved_threads(options.parallel_threads),
                time_ms: options.time_ms,
                stylesheet_sig: stylesheet_signature_before,
                dom_sig: pre_dom_sig,
                cached_post_styles: Arc::clone(&cached_post_styles),
                resolved: Mutex::new(None),
            }));
            reusable_stylesheets = Some((collection, summary, fonts, stylesheet_signature_before));
            if std::env::var_os("MEGI_TRACE_PHASES").is_some() {
                eprintln!(
                    "styles pre-script: collect={collect_time:?} resolve=deferred \
                     fetch={styles_fetch:?} total={:?}",
                    pre_start.elapsed()
                );
            }
        }
        styles_pre_script = pre_start.elapsed().saturating_sub(styles_fetch);
    }
    PreScriptStyles {
        lazy,
        reusable_stylesheets,
        styles_fetch,
        styles_pre_script,
        cached_post_styles,
    }
}
