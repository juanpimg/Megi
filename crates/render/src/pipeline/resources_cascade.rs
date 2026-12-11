//! Cascade-pool construction for the resource stage (split from
//! `resources` for the per-file size cap): reuse the pre-script stylesheet
//! collection when its signature still matches, otherwise collect author
//! styles through the shared CSS cache.

use std::sync::Arc;

use megi_core::Document;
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
