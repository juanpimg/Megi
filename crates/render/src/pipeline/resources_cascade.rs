//! Cascade-pool construction for the resource stage (split from
//! `resources` for the per-file size cap): reuse the pre-script stylesheet
//! collection when its signature still matches, otherwise collect author
//! styles through the shared CSS cache.

use std::sync::Arc;

use megi_core::{Document, NodeId};
use megi_net::{ResourceLoader, Url};

use super::styles::{StyleSummary, collect_styles_cached};
use crate::RenderError;

/// Inputs for [`build_cascade_pool`].
pub(super) struct CascadePoolInput<'a> {
    pub reusable: Option<(
        Arc<megi_css::StyleCollection>,
        StyleSummary,
        Vec<crate::webfonts::LocatedFontFace>,
        u64,
    )>,
    pub document: &'a Document,
    pub base_url: &'a Url,
    pub loader: &'a mut ResourceLoader,
    pub options: &'a crate::RenderOptions,
    pub media_context: &'a megi_css::MediaContext,
    pub csp: Option<&'a megi_net::csp::ContentSecurityPolicy>,
    pub shared_css_cache: Option<&'a crate::cache::SharedCssCache>,
    pub pre_warnings: Vec<String>,
    pub post_sheet_sig: u64,
}

/// The built cascade pool plus buffered style warnings (original order:
/// inline-SVG warnings are prepended by the caller).
pub(super) struct CascadePool {
    pub collection: Arc<megi_css::StyleCollection>,
    pub summary: StyleSummary,
    pub fonts: Vec<crate::webfonts::LocatedFontFace>,
    pub warnings: Vec<String>,
}

/// Builds the cascade pool before inline SVGs are serialized: it already
/// contains `<link>` stylesheets, `@import`s and custom properties, which
/// the `currentColor` pass consumes (CSS Color 4 §5, CSS Variables 1 §3).
pub(super) fn build_cascade_pool(input: CascadePoolInput<'_>) -> Result<CascadePool, RenderError> {
    let CascadePoolInput {
        reusable,
        document,
        base_url,
        loader,
        options,
        media_context,
        csp,
        shared_css_cache,
        mut pre_warnings,
        post_sheet_sig,
    } = input;
    let mut warnings = Vec::new();
    let (collection, summary, fonts) = match reusable {
        Some((collection, summary, fonts, stylesheet_signature_before))
            if post_sheet_sig == stylesheet_signature_before =>
        {
            warnings.extend(pre_warnings);
            (collection, summary, fonts)
        }
        _ => {
            warnings.append(&mut pre_warnings);
            let super::imports::AuthorsCollected {
                collection,
                summary,
                fonts,
                ..
            } = collect_styles_cached(
                document,
                base_url,
                loader,
                options,
                &media_context.clone(),
                csp,
                shared_css_cache,
                &mut warnings,
            )?;
            (Arc::new(collection), summary, fonts)
        }
    };
    Ok(CascadePool {
        collection,
        summary,
        fonts,
        warnings,
    })
}

// Transition-baseline resolution (split from `resources` for the cap).

use std::collections::HashMap;

use super::state::{CachedPostStyles, style_dom_signature};

pub(super) struct BaselineResolution {
    pub pre_inline_sig: Option<u128>,
    pub cache_matches_snapshot: bool,
    pub dom_unchanged: bool,
    pub transition_baseline: Option<Arc<HashMap<NodeId, megi_css::ComputedStyle>>>,
}

/// Resolves the pre-inline-signature/cache-match pair and the transition
/// baseline (the deferred pre-script cascade stays unresolved when the
/// document is unchanged or no transition can run).
#[allow(clippy::too_many_arguments)]
pub(super) fn resolve_transition_baseline(
    cached_entry: &Option<CachedPostStyles>,
    pre_script_lazy: &Option<Arc<dyn crate::scripts::LazyStyleSnapshot>>,
    document: &Document,
    post_sheet_sig: u64,
    transition_from_styles: &Option<Arc<HashMap<NodeId, megi_css::ComputedStyle>>>,
    stylesheet_collection: &megi_css::StyleCollection,
) -> BaselineResolution {
    // Only pay the whole-tree signature when a pre-script snapshot exists to compare.
    let pre_inline_sig = if cached_entry.is_some() || pre_script_lazy.is_some() {
        Some(style_dom_signature(document))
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
    // The pre-script cascade is the transition baseline only for a document scripts
    // actually mutated, and only when the page can run a transition at all.
    #[cfg(feature = "js")]
    let inline_transition = super::state::has_inline_timeline_hints(document).1;
    #[cfg(not(feature = "js"))]
    let inline_transition = false;
    let needs_pre_script_baseline = transition_from_styles.is_none()
        && pre_script_lazy.is_some()
        && !dom_unchanged
        && (stylesheet_collection.may_have_transitions() || inline_transition);
    let transition_baseline: Option<Arc<HashMap<NodeId, megi_css::ComputedStyle>>> =
        transition_from_styles.clone().or_else(|| {
            if needs_pre_script_baseline {
                pre_script_lazy.as_ref().map(|lazy| lazy.styles())
            } else {
                None
            }
        });

    BaselineResolution {
        pre_inline_sig,
        cache_matches_snapshot,
        dom_unchanged,
        transition_baseline,
    }
}
