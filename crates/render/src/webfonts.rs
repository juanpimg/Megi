//! Web-font (`@font-face`) collection, fetching and registration (Phase 6).
//!
//! ## Pipeline
//!
//! 1. The CSS layer exposes [`megi_css::FontFaceRule`]s per stylesheet (no I/O there).
//! 2. This module deduplicates sources by final URL, fetches them with the shared
//!    [`megi_net::ResourceLoader`] (so `--no-network` and the HTTP cache apply), decodes WOFF2
//!    into sfnt bytes with [`megi_fonts::decode_web_font`] and registers each face under its CSS
//!    `font-family` alias with [`megi_fonts::FontDatabase::load_font_data_family`]. Transfers go
//!    through the webfonts fetch module, which batches up to
//!    [`megi_net::MAX_BATCH_CONCURRENCY`] faces per round trip while the registry keeps walking
//!    the faces in declaration order: the painted bytes never depend on the transfer schedule.
//! 3. The resulting database starts from the deterministic bundled faces (optionally plus
//!    installed system faces in the opt-in Chrome-parity mode) and is used by **both** layout
//!    (`megi_layout::FontTextMeasurer`) and paint
//!    (`megi_paint::rasterize_display_list_with_font_database`).
//!
//! ## Limits (fixed, non-fatal warnings)
//!
//! - at most **128** font faces attempted per render;
//! - at most **16 MiB** per source (half the page budget);
//! - at most **32 MiB** of accepted encoded bytes in total;
//! - `--no-network` skips `http(s)` sources with a warning and falls back to the bundled
//!   fonts; failed/decode-error faces also become non-fatal warnings.

use megi_core::NodeId;
use megi_fonts::FontDatabase;
use megi_net::{ResourceLoader, Url};

use crate::webfonts_fetch::{Allowance, ByteCaps, Candidate, FaceSources, Fetched};

/// Maximum number of `@font-face` sources attempted per render.
pub const MAX_WEB_FONTS: usize = 128;
/// Maximum encoded bytes accepted for a single web font: half of
/// [`MAX_WEB_FONT_TOTAL_BYTES`].
///
/// The page budget is what bounds memory, so a per-file cap is only about starvation: one
/// face must never eat the whole budget and leave the faces declared after it unloadable
/// (#665). Half the budget keeps the 32 MiB page total meaningful while admitting real
/// faces the old 8 MiB cap discarded — the measured case is `NotoSans-Japanese`
/// (9,586,480 B, an uncompressed TTF so encoded == decoded) on iana.org.
///
/// CSS Fonts 4 §4.3.3 defines the `src` candidate list but no byte budget at all, so both
/// caps are engine policy; the transport bound
/// ([`megi_net::http::DEFAULT_MAX_RESPONSE_BYTES`]) must stay at or above this one or the
/// extra allowance would be dead.
pub const MAX_WEB_FONT_BYTES: usize = MAX_WEB_FONT_TOTAL_BYTES / 2;
/// Maximum encoded bytes accepted for all web fonts in one render.
pub const MAX_WEB_FONT_TOTAL_BYTES: usize = 32 * 1024 * 1024;

// A single face may never exceed the transport's own response cap (the allowance would be
// unreachable) and never take the whole page budget (the faces declared after it would
// starve, #665).
const _: () = assert!(MAX_WEB_FONT_BYTES <= megi_net::http::DEFAULT_MAX_RESPONSE_BYTES);
const _: () = assert!(MAX_WEB_FONT_BYTES * 2 == MAX_WEB_FONT_TOTAL_BYTES);

/// Defensive caps applied while loading `@font-face` web fonts (#531).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WebFontLimits {
    /// Maximum number of `@font-face` sources attempted per render.
    pub max_web_fonts: usize,
    /// Maximum encoded bytes accepted for a single web font.
    pub max_web_font_bytes: usize,
    /// Maximum encoded bytes accepted for all web fonts in one render.
    pub max_total_web_font_bytes: usize,
}

impl Default for WebFontLimits {
    fn default() -> Self {
        Self {
            max_web_fonts: MAX_WEB_FONTS,
            max_web_font_bytes: MAX_WEB_FONT_BYTES,
            max_total_web_font_bytes: MAX_WEB_FONT_TOTAL_BYTES,
        }
    }
}

/// Result of the web-font stage.
pub struct LoadedWebFonts {
    /// Bundled faces plus every successfully decoded `@font-face` alias.
    pub database: FontDatabase,
    /// Faces registered under their CSS family.
    pub loaded: usize,
    /// Faces dropped before fetching because their `unicode-range` cannot match the text.
    pub skipped: usize,
    /// Faces skipped/failed (network, caps, decode, invalid data).
    pub failed: usize,
    /// Encoded bytes of the successfully loaded fonts.
    pub bytes: usize,
}

pub use crate::webfonts_fetch::LocatedFontFace;

/// Collects `@font-face` rules from all author sheets (including `@import`ed ones).
/// Returns them in cascade order, paired with the base URL used to resolve `src` URLs.
/// Fetches, decodes and registers every usable `@font-face` source using default [`WebFontLimits`].
pub fn load_webfonts(
    faces: &[LocatedFontFace],
    loader: &mut ResourceLoader,
    no_network: bool,
    warnings: &mut Vec<String>,
) -> LoadedWebFonts {
    load_webfonts_with_limits(
        faces,
        loader,
        no_network,
        WebFontLimits::default(),
        warnings,
    )
}

/// Fetches, decodes and registers every usable `@font-face` source under explicit [`WebFontLimits`].
///
/// Faces are independent: one face that fails (bad URL, rejected by `--no-network`, oversized,
/// undecodable) no longer starves the faces declared after it. Only sources that actually reach
/// the loader count toward [`WebFontLimits::max_web_fonts`], and each face contributes one entry to
/// [`LoadedWebFonts::failed`] when none of its candidates worked (#665, #531).
pub fn load_webfonts_with_limits(
    faces: &[LocatedFontFace],
    loader: &mut ResourceLoader,
    no_network: bool,
    limits: WebFontLimits,
    warnings: &mut Vec<String>,
) -> LoadedWebFonts {
    load_webfonts_with_csp(faces, loader, no_network, limits, None, warnings)
}

/// Like [`load_webfonts_with_limits`] but enforces a Content Security Policy (`font-src`, #1526).
pub fn load_webfonts_with_csp(
    faces: &[LocatedFontFace],
    loader: &mut ResourceLoader,
    no_network: bool,
    limits: WebFontLimits,
    csp: Option<(&megi_net::csp::ContentSecurityPolicy, &Url)>,
    warnings: &mut Vec<String>,
) -> LoadedWebFonts {
    load_webfonts_with_system_fonts(faces, loader, no_network, limits, csp, false, warnings)
}

/// Like [`load_webfonts_with_csp`] but optionally loads installed system faces too.
///
/// CSS Fonts 4 §3.1: a system-backed database resolves generic `sans-serif` to the
/// platform default face (Noto Sans on Linux, like Chrome). `system_fonts = false`
/// (the default) keeps the bundled-only database so deterministic goldens do not change.
pub fn load_webfonts_with_system_fonts(
    faces: &[LocatedFontFace],
    loader: &mut ResourceLoader,
    no_network: bool,
    limits: WebFontLimits,
    csp: Option<(&megi_net::csp::ContentSecurityPolicy, &Url)>,
    system_fonts: bool,
    warnings: &mut Vec<String>,
) -> LoadedWebFonts {
    load_webfonts_for_text(
        faces,
        loader,
        no_network,
        limits,
        csp,
        system_fonts,
        None,
        &[],
        warnings,
    )
}

/// Like [`load_webfonts_with_system_fonts`] but skips faces whose `unicode-range` cannot
/// match `text` (CSS Fonts 4 §4.5).
///
/// Google-Fonts-style sheets declare one subset per script for every weight, so a Latin page
/// used to download Cyrillic, Greek and Vietnamese glyf tables it could never draw with.
#[allow(clippy::too_many_arguments)]
pub fn load_webfonts_for_document(
    document: &megi_core::Document,
    styles: &std::collections::HashMap<NodeId, megi_css::ComputedStyle>,
    faces: &[LocatedFontFace],
    loader: &mut ResourceLoader,
    no_network: bool,
    limits: WebFontLimits,
    csp: Option<(&megi_net::csp::ContentSecurityPolicy, &Url)>,
    system_fonts: bool,
    warnings: &mut Vec<String>,
) -> LoadedWebFonts {
    // With no `@font-face` rules there is nothing to filter; skip the whole-document
    // codepoint walk that dominates this path on pages without webfonts.
    let used_ranges = if faces.is_empty() {
        Vec::new()
    } else {
        super::font_subsets::used_codepoint_ranges(document)
    };
    let used_faces = super::font_subsets::used_face_keys(styles);
    load_webfonts_for_text(
        faces,
        loader,
        no_network,
        limits,
        csp,
        system_fonts,
        (!faces.is_empty()).then_some(used_ranges.as_slice()),
        &used_faces,
        warnings,
    )
}

#[allow(clippy::too_many_arguments)]
fn load_webfonts_for_text(
    faces: &[LocatedFontFace],
    loader: &mut ResourceLoader,
    no_network: bool,
    limits: WebFontLimits,
    csp: Option<(&megi_net::csp::ContentSecurityPolicy, &Url)>,
    system_fonts: bool,
    used: Option<&[(u32, u32)]>,
    used_faces: &[(String, u16, bool)],
    warnings: &mut Vec<String>,
) -> LoadedWebFonts {
    let db_start = std::time::Instant::now();
    let mut database = if system_fonts {
        FontDatabase::new_with_bundled_and_system_fonts()
    } else {
        let mut bundled = FontDatabase::new_with_bundled_fonts();
        // A system lookup scans every installed face (~700 ms, ~1 GiB peak on
        // erlang.org), so bundled-only renders stay self-contained.
        bundled.set_allow_system_fallback(false);
        bundled
    };
    if std::env::var_os("MEGI_TRACE_FONTS").is_some() {
        eprintln!(
            "trace: fonts database {} ms",
            db_start.elapsed().as_millis()
        );
    }
    let caps = ByteCaps {
        per_source: limits.max_web_font_bytes,
        page_total: limits.max_total_web_font_bytes,
    };
    let mut loaded = 0usize;
    let mut failed = 0usize;
    let mut bytes = 0usize;
    let mut attempts = 0usize;

    // Only trust the style filter when it leaves something: a page whose faces are all
    // unreferenced (styled by script later, say) keeps its full set rather than none.
    let retain_by_use = super::font_subsets::retains_by_use(faces, used_faces);
    // Plan only the faces the page can actually use: the transfer batches faces, so a
    // planned-but-dropped subset makes a wave wait for a file nobody will paint with.
    let (usable, skipped) =
        super::font_subsets::usable_faces(faces, used, used_faces, retain_by_use);
    let mut sources = FaceSources::plan(&usable, no_network, csp);
    'faces: for (index, (_, face)) in usable.iter().enumerate() {
        if attempts >= limits.max_web_fonts {
            let remaining = usable.len() - index;
            failed += remaining;
            warnings.push(format!(
                "skipping @font-face \"{}\": max web fonts per render ({}) reached",
                face.family, limits.max_web_fonts
            ));
            break;
        }
        if sources.is_empty(index) {
            failed += 1;
            warnings.push(format!(
                "skipping @font-face \"{}\": no supported src",
                face.family
            ));
            continue;
        }
        let mut last_warning: Option<String> = None;
        for candidate in 0..sources.candidates(index) {
            match sources.candidate(index, candidate) {
                Candidate::Duplicate => continue,
                Candidate::Warning(warning) => {
                    last_warning = Some(warning.to_owned());
                    continue;
                }
                Candidate::Fetch => {}
            }
            if attempts >= limits.max_web_fonts {
                last_warning = Some(format!(
                    "skipping @font-face \"{}\": max web fonts per render ({}) reached",
                    face.family, limits.max_web_fonts
                ));
                break;
            }
            attempts += 1;
            let allowance = Allowance {
                attempts_left: limits.max_web_fonts - attempts,
                bytes_left: limits.max_total_web_font_bytes.saturating_sub(bytes),
            };
            let fetch_start = std::time::Instant::now();
            let fetched = sources.fetch(index, candidate, loader, caps, allowance);
            if std::env::var_os("MEGI_TRACE_FONTS").is_some() {
                eprintln!(
                    "trace: font fetch face {index} candidate {candidate} {} ms {}",
                    fetch_start.elapsed().as_millis(),
                    sources.url(index, candidate)
                );
            }
            let (encoded, sfnt) = match fetched {
                Fetched::Rejected(warning) => {
                    last_warning = Some(warning);
                    continue;
                }
                Fetched::Ready { encoded, sfnt } => (encoded, sfnt),
            };
            // A wave fetches several faces at once, so `bytes_left` inside the
            // fetch is a snapshot: faces that each fit the remaining budget can
            // still add up past it. The invariant that matters is the page budget
            // of the bytes actually registered.
            if bytes + encoded > limits.max_total_web_font_bytes {
                last_warning = Some(format!(
                    "web font {} exceeds the total budget ({} bytes)",
                    sources.url(index, candidate),
                    limits.max_total_web_font_bytes
                ));
                continue;
            }
            match database.load_font_data_family_with_unicode_ranges(
                &face.family,
                sfnt,
                face.unicode_ranges.clone(),
            ) {
                Ok(()) => {
                    loaded += 1;
                    bytes += encoded;
                    continue 'faces;
                }
                Err(error) => {
                    last_warning = Some(format!(
                        "cannot register web font {} for \"{}\": {error}",
                        sources.url(index, candidate),
                        face.family
                    ));
                }
            }
        }
        failed += 1;
        if let Some(warning) = last_warning {
            warnings.push(warning);
        }
    }

    LoadedWebFonts {
        database,
        loaded,
        failed,
        skipped,
        bytes,
    }
}

#[cfg(test)]
#[path = "webfonts_tests.rs"]
mod tests;
