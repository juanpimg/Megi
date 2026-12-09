//! Recursive `@import` loading, cascade ordering and stylesheet signatures.
//!
//! Moved verbatim from `lib.rs`.

use std::collections::HashMap;

use megi_net::{ResourceLoader, Url};

use super::state_stylesheet_text::load_stylesheet_text;
use super::styles::{StyleSummary, account_css_bytes};
use crate::{RenderError, RenderOptions};
use crate::{stylesheets, webfonts};

/// Pre-parsed external `<link>` sheets (with their resolved `@import`s in cascade order)
/// keyed by `Url::cache_key()`.
pub(crate) use super::stylesheet_signature::stylesheet_signature;

#[cfg_attr(not(feature = "js"), allow(dead_code))]
pub(crate) type ExternalSheetCache =
    HashMap<String, Vec<(Option<megi_css::ImportRule>, megi_css::Stylesheet)>>;

/// Mutable state shared by the recursive `@import` walk.
struct ImportWalk<'a> {
    loader: &'a mut ResourceLoader,
    options: &'a RenderOptions,
    media: &'a megi_css::MediaContext,
    base_url: &'a Url,
    csp: Option<&'a megi_net::csp::ContentSecurityPolicy>,
    css_cache: Option<&'a crate::cache::SharedCssCache>,
    warnings: &'a mut Vec<String>,
    visited: std::collections::HashSet<String>,
    loaded: usize,
    /// Loads attempted (successful or not), bounded by `max_stylesheets`.
    attempts: usize,
    /// Whether the attempt-cap warning was already pushed (one per walk).
    cap_warned: bool,
    /// Whether the CSS byte-budget warning was already pushed (one per walk, #654).
    budget_warned: bool,
    /// Total @import entries processed (including skipped), bounded to prevent
    /// unbounded CPU on trivial imports (#524).
    total_imports: usize,
    skipped: usize,
    max_depth: usize,
    css_bytes: &'a mut usize,
    /// Wall time spent inside the resource loader for these sheets. Kept apart from the
    /// parsing/cascade cost so `styles_pre_script` reports our own work: a sheet served
    /// from a slow origin would otherwise decide whether the budget passes.
    fetch_time: &'a mut std::time::Duration,
}

/// Loads one sheet through the walk's loader, charging the wall time to `fetch_time`.
///
/// The body is identical to calling [`load_stylesheet_text`] directly; the split exists so
/// the pre-script budget can subtract network latency while the fetch stays visible in
/// [`crate::RenderTimings::styles_fetch`].
fn load_timed(
    walk: &mut ImportWalk<'_>,
    url: &Url,
    integrity: Option<&str>,
    use_cors: bool,
) -> Result<Option<String>, RenderError> {
    let started = std::time::Instant::now();
    let loaded = load_stylesheet_text(
        url,
        integrity,
        walk.loader,
        walk.options,
        walk.warnings,
        use_cors,
    );
    *walk.fetch_time += started.elapsed();
    loaded
}

/// The author sheets plus what acquiring them cost.
///
/// `fetch_time` is kept out of [`megi_css::StyleCollection`] on purpose: the pre-script
/// budget measures the engine's own work, so a slow origin cannot decide whether the
/// style stage passes ([`crate::RenderTimings::styles_pre_script`]).
pub(crate) struct AuthorsCollected {
    pub(crate) collection: megi_css::StyleCollection,
    pub(crate) summary: StyleSummary,
    pub(crate) fonts: Vec<webfonts::LocatedFontFace>,
    /// Wall time spent inside the resource loader (network, TLS, pooled reuse).
    pub(crate) fetch_time: std::time::Duration,
}

fn parse_cached_sheet(
    css_cache: Option<&crate::cache::SharedCssCache>,
    css_text: &str,
) -> megi_css::Stylesheet {
    match css_cache {
        Some(cache) => cache.parse_stylesheet(css_text),
        None => megi_css::parse_stylesheet(css_text),
    }
}

/// Adds an author sheet, scoping it to its shadow tree when it has one
/// (CSS Scoping Level 1 §3).
fn add_author_stylesheet(
    collection: &mut megi_css::StyleCollection,
    sheet: &megi_css::Stylesheet,
    shadow: Option<megi_css::ShadowContext>,
) {
    match shadow {
        Some(shadow) => {
            collection.add_stylesheet_with_shadow(sheet, megi_css::Origin::Author, shadow)
        }
        None => collection.add_stylesheet(sheet, megi_css::Origin::Author),
    }
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn build_author_stylesheet_collection(
    collected: &stylesheets::CollectedStyles,
    base_url: &Url,
    loader: &mut ResourceLoader,
    options: &RenderOptions,
    media: &megi_css::MediaContext,
    csp: Option<&megi_net::csp::ContentSecurityPolicy>,
    css_cache: Option<&crate::cache::SharedCssCache>,
    warnings: &mut Vec<String>,
) -> Result<AuthorsCollected, RenderError> {
    // Top-level `<link rel=stylesheet>` sources are independent transfers. Warm the
    // loader's cache in one bounded batch before the declaration-order walk so the
    // serial `load_stylesheet_text` calls become cache hits; the walk still parses and
    // adds sheets in document order, so cascade order and failure warnings are unchanged.
    // Only HTTP(S) sources benefit from the batch, and blocked/`--no-network` sources
    // must not be fetched here (the per-source path owns their warning).
    let prefetch: Vec<(&Url, bool, bool)> = collected
        .sources
        .iter()
        .filter_map(|source| match source {
            stylesheets::CssSource::External {
                url, crossorigin, ..
            } if !options.no_network
                && matches!(
                    url.scheme(),
                    megi_net::Scheme::Http | megi_net::Scheme::Https
                )
                && csp.is_none_or(|policy| policy.allows_external_style(url, base_url)) =>
            {
                Some((url, *crossorigin, true))
            }
            _ => None,
        })
        .take(options.max_stylesheets)
        .collect();
    let mut fetch_time = std::time::Duration::ZERO;
    if prefetch.len() > 1 {
        let started = std::time::Instant::now();
        let _ = loader.load_many_checked(&prefetch);
        fetch_time += started.elapsed();
    }

    let mut collection = megi_css::create_user_agent_style_collection();
    collection.media = media.clone();
    // WHATWG HTML §15.3.2: with scripting enabled the UA sheet hides `<noscript>`
    // (`display: none`); its contents are raw text (§13.2.6.4.7) and must not paint.
    // Expressed here because the `megi-css` UA sheet is unconditional.
    if options.scripting_enabled() {
        collection.add_css("noscript { display: none; }", megi_css::Origin::UserAgent);
    }
    let mut font_faces: Vec<webfonts::LocatedFontFace> = Vec::new();
    let mut summary = StyleSummary {
        external_stylesheets: 0,
        inline_stylesheets: 0,
        css_bytes: 0,
        imports_loaded: 0,
        imports_skipped: 0,
        max_import_depth: 0,
        media_skipped: collected.media_skipped,
        sheets_capped: false,
        #[cfg(feature = "js")]
        external_sheets: HashMap::new(),
    };
    let mut walk = ImportWalk {
        loader,
        options,
        media,
        base_url,
        csp,
        css_cache,
        warnings,
        visited: std::collections::HashSet::new(),
        loaded: 0,
        attempts: 0,
        cap_warned: false,
        budget_warned: false,
        total_imports: 0,
        skipped: 0,
        max_depth: 0,
        css_bytes: &mut summary.css_bytes,
        fetch_time: &mut fetch_time,
    };

    for source in &collected.sources {
        match source {
            stylesheets::CssSource::Inline {
                text,
                nonce,
                shadow,
                ..
            } => {
                if let Some(policy) = walk.csp
                    && !policy.allows_inline_style(nonce.as_deref(), text)
                {
                    walk.warnings.push(
                        "skipping inline <style>: blocked by Content-Security-Policy".to_owned(),
                    );
                    continue;
                }
                summary.inline_stylesheets += 1;
                if !account_css_bytes(walk.css_bytes, text.len(), options) {
                    if !summary.sheets_capped {
                        summary.sheets_capped = true;
                        walk.warnings.push(format!(
                            "CSS byte budget reached ({}); further sheets are skipped",
                            options.max_total_css_bytes
                        ));
                    }
                    continue;
                }
                let sheet = parse_cached_sheet(walk.css_cache, text);
                font_faces.extend(
                    sheet
                        .font_faces
                        .iter()
                        .cloned()
                        .map(|face| (base_url.clone(), face)),
                );
                walk_imports(
                    &mut collection,
                    &sheet,
                    base_url,
                    0,
                    options.max_stylesheets,
                    false,
                    *shadow,
                    &mut walk,
                    &mut font_faces,
                    None,
                )?;
                add_author_stylesheet(&mut collection, &sheet, *shadow);
            }
            stylesheets::CssSource::External {
                url,
                crossorigin,
                integrity,
                shadow,
                ..
            } => {
                if let Some(policy) = walk.csp
                    && !policy.allows_external_style(url, base_url)
                {
                    walk.warnings.push(format!(
                        "skipping stylesheet {url}: blocked by Content-Security-Policy"
                    ));
                    continue;
                }
                summary.external_stylesheets += 1;
                let total_sheets = summary.external_stylesheets + walk.loaded;
                if total_sheets > options.max_stylesheets {
                    // #654: degrade instead of failing the whole render.
                    if !summary.sheets_capped {
                        summary.sheets_capped = true;
                        walk.warnings.push(format!(
                            "stylesheet cap reached ({}); further sheets are skipped",
                            options.max_stylesheets
                        ));
                    }
                    continue;
                }
                let Some(text) = load_timed(&mut walk, url, integrity.as_deref(), *crossorigin)?
                    .map(|text| super::css_urls::absolutize_css_urls(&text, url))
                else {
                    continue;
                };
                if !account_css_bytes(walk.css_bytes, text.len(), options) {
                    if !summary.sheets_capped {
                        summary.sheets_capped = true;
                        walk.warnings.push(format!(
                            "CSS byte budget reached ({}); further sheets are skipped",
                            options.max_total_css_bytes
                        ));
                    }
                    continue;
                }
                // Register the top-level URL so an import cycle back to it is detected.
                walk.visited.insert(url.cache_key());
                let sheet = parse_cached_sheet(walk.css_cache, &text);
                font_faces.extend(
                    sheet
                        .font_faces
                        .iter()
                        .cloned()
                        .map(|face| (url.clone(), face)),
                );
                #[cfg(feature = "js")]
                let mut sheet_log = Vec::new();
                walk_imports(
                    &mut collection,
                    &sheet,
                    url,
                    0,
                    options.max_stylesheets,
                    *crossorigin,
                    *shadow,
                    &mut walk,
                    &mut font_faces,
                    {
                        #[cfg(feature = "js")]
                        {
                            Some(&mut sheet_log)
                        }
                        #[cfg(not(feature = "js"))]
                        {
                            None
                        }
                    },
                )?;
                add_author_stylesheet(&mut collection, &sheet, *shadow);
                #[cfg(feature = "js")]
                {
                    sheet_log.push((None, sheet));
                    summary.external_sheets.insert(url.cache_key(), sheet_log);
                }
            }
        }
    }
    // css_bytes is shared with walk.
    summary.imports_loaded = walk.loaded;
    summary.imports_skipped = walk.skipped;
    summary.max_import_depth = walk.max_depth;
    Ok(AuthorsCollected {
        collection,
        summary,
        fonts: font_faces,
        fetch_time,
    })
}

/// Recursively loads and adds the `@import`ed sheets of `sheet` **before** its own rules.
///
/// Ordering per CSS: for each import in document order, first the imported sheet's own
/// imports, then the imported sheet's rules (via
/// [`megi_css::StyleCollection::add_import_stylesheet`], which also re-checks the media gate).
#[allow(clippy::too_many_arguments)]
fn walk_imports(
    collection: &mut megi_css::StyleCollection,
    sheet: &megi_css::Stylesheet,
    sheet_url: &Url,
    depth: usize,
    max_total_sheets: usize,
    use_cors: bool,
    shadow: Option<megi_css::ShadowContext>,
    walk: &mut ImportWalk<'_>,
    font_faces: &mut Vec<webfonts::LocatedFontFace>,
    mut sheet_log: Option<&mut Vec<(Option<megi_css::ImportRule>, megi_css::Stylesheet)>>,
) -> Result<(), RenderError> {
    super::import_wave::prefetch_direct_imports(
        sheet,
        sheet_url,
        &mut *walk.loader,
        walk.csp,
        walk.base_url,
        walk.media,
        &walk.visited,
        use_cors,
    );

    'imports: for import in &sheet.imports {
        // Bound total import entries (including skipped) to prevent unbounded
        // CPU on a sheet with thousands of trivial @imports (#524).
        const MAX_TOTAL_IMPORTS: usize = 10_000;
        if walk.total_imports >= MAX_TOTAL_IMPORTS {
            if !walk.cap_warned {
                walk.cap_warned = true;
                walk.warnings.push(format!(
                    "import cap reached ({MAX_TOTAL_IMPORTS}); further @imports are skipped"
                ));
            }
            break 'imports;
        }
        walk.total_imports += 1;
        let effective_depth = walk.options.max_import_depth.min(32);
        if depth >= effective_depth {
            walk.skipped += 1;
            walk.warnings.push(format!(
                "skipping @import \"{}\" at depth {depth}: max_import_depth={} exceeded",
                import.url, effective_depth
            ));
            continue;
        }
        let url = match sheet_url.join(&import.url) {
            Ok(url) => url,
            Err(error) => {
                walk.skipped += 1;
                walk.warnings.push(format!(
                    "skipping invalid @import \"{}\": {error}",
                    import.url
                ));
                continue;
            }
        };
        if let Some(policy) = walk.csp
            && !policy.allows_external_style(&url, walk.base_url)
        {
            walk.skipped += 1;
            walk.warnings.push(format!(
                "skipping @import {url}: blocked by Content-Security-Policy"
            ));
            continue;
        }
        if stylesheets::ensure_supported_scheme(&url).is_err() {
            walk.skipped += 1;
            walk.warnings
                .push(format!("skipping @import {url}: unsupported URL scheme"));
            continue;
        }
        if !megi_css::evaluate_media(&import.media, walk.media) {
            walk.skipped += 1;
            continue;
        }
        // Deduplicate by final URL (also breaks import cycles).
        if !walk.visited.insert(url.cache_key()) {
            walk.skipped += 1;
            continue;
        }
        // #654: the sheet cap skips further imports instead of failing the render.
        if walk.loaded + 1 > max_total_sheets {
            walk.skipped += 1;
            if !walk.cap_warned {
                walk.cap_warned = true;
                walk.warnings.push(format!(
                    "stylesheet cap reached ({max_total_sheets}); further imports are skipped"
                ));
            }
            continue;
        }
        // `loaded` only counts successes: failed imports would otherwise fetch without
        // limit (one request per unique URL in the stylesheet). Report the cap once.
        if walk.attempts >= max_total_sheets {
            walk.skipped += 1;
            if !walk.cap_warned {
                walk.cap_warned = true;
                walk.warnings.push(format!(
                    "skipping further @imports: more than {max_total_sheets} stylesheet loads attempted (cap)"
                ));
            }
            continue;
        }
        walk.attempts += 1;
        let Some(text) = load_timed(walk, &url, None, use_cors)?
            .map(|text| super::css_urls::absolutize_css_urls(&text, &url))
        else {
            continue;
        };
        if !account_css_bytes(walk.css_bytes, text.len(), walk.options) {
            walk.skipped += 1;
            if !walk.budget_warned {
                walk.budget_warned = true;
                walk.warnings.push(format!(
                    "CSS byte budget reached ({}); further imports are skipped",
                    walk.options.max_total_css_bytes
                ));
            }
            continue;
        }
        let imported = parse_cached_sheet(walk.css_cache, &text);
        walk.loaded += 1;
        walk.max_depth = walk.max_depth.max(depth + 1);
        font_faces.extend(
            imported
                .font_faces
                .iter()
                .cloned()
                .map(|face| (url.clone(), face)),
        );
        // Imported sheet's own imports first, then its rules at this cascade position.
        walk_imports(
            collection,
            &imported,
            &url,
            depth + 1,
            max_total_sheets,
            use_cors,
            shadow,
            walk,
            font_faces,
            sheet_log.as_deref_mut(),
        )?;
        // An import inside a shadow sheet stays scoped to that shadow tree.
        match shadow {
            Some(shadow) => {
                collection.add_import_stylesheet_with_shadow(
                    import,
                    &imported,
                    megi_css::Origin::Author,
                    shadow,
                );
            }
            None => {
                collection.add_import_stylesheet(import, &imported, megi_css::Origin::Author);
            }
        }
        if let Some(log) = sheet_log.as_deref_mut() {
            log.push((Some(import.clone()), imported));
        }
    }
    Ok(())
}
