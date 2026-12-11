//! Timeline-measurement provider wiring for the scripting stage.
//!
//! Split out of `pipeline/script.rs` so the stage body stays within the file-size cap. The
//! closure answers layout questions while an animation timeline is being advanced.

use std::sync::Arc;

use megi_core::Document;
use megi_css::MediaContext;

use super::state::{self, SharedPostStylesCache};
use super::styles::StyleSummary;
use crate::scripts::{LazyStyleSnapshot, ScriptingHostContext};
use crate::webfonts::LocatedFontFace;

pub(crate) struct Context<'a> {
    pub(crate) host: &'a mut ScriptingHostContext,
    pub(crate) options: &'a crate::RenderOptions,
    pub(crate) media: &'a MediaContext,
    pub(crate) base_url: &'a megi_net::Url,
    pub(crate) csp: Option<&'a megi_net::csp::ContentSecurityPolicy>,
    pub(crate) pre_styles: &'a Option<Arc<dyn LazyStyleSnapshot>>,
    pub(crate) reusable: &'a Option<(
        Arc<megi_css::StyleCollection>,
        StyleSummary,
        Vec<LocatedFontFace>,
        u64,
    )>,
    pub(crate) cache: &'a SharedPostStylesCache,
}

/// Install the provider used to sample layout while scripts advance a timeline.
pub(crate) fn install(ctx: Context<'_>) {
    let Context {
        host,
        options,
        media,
        base_url,
        csp,
        pre_styles,
        reusable,
        cache,
    } = ctx;
    host.animation_time_ms = options.time_ms;
    let explicit_transition_from = options.transition_from_styles.clone();
    let lazy_pre_styles = pre_styles.clone();
    let timeline_media = media.clone();
    let timeline_base = base_url.clone();
    let timeline_csp = csp.cloned();
    let timeline_viewport = (
        options.viewport.width as f32,
        options.viewport.height as f32,
    );
    let pre_collection = reusable
        .as_ref()
        .map(|(collection, _, _, _)| Arc::clone(collection));
    let pre_sheet_sig = reusable.as_ref().map(|(_, _, _, sig)| *sig).unwrap_or(0);
    let external_sheets = reusable
        .as_ref()
        .map(|(_, summary, _, _)| summary.external_sheets.clone())
        .unwrap_or_default();
    let timeline_cache = Arc::clone(cache);
    host.timeline_events_provider = Some(Arc::new(move |post_doc: &Document, elapsed_ms: f32| {
        // Only a script that actually advances a timeline resolves the pre-script
        // cascade; pages without transitions/animations never pay for it.
        let transition_from = explicit_transition_from
            .clone()
            .or_else(|| lazy_pre_styles.as_ref().map(|lazy| lazy.styles()));
        state::collect_timeline_events(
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
    }));
}
