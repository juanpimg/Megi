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
    let used_ranges = super::font_subsets::used_codepoint_ranges(document);
    let used_faces = super::font_subsets::used_face_keys(styles);
    load_webfonts_for_text(
        faces,
        loader,
        no_network,
        limits,
        csp,
        system_fonts,
        Some(&used_ranges),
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
    used_faces: &[(String, u16)],
    warnings: &mut Vec<String>,
) -> LoadedWebFonts {
    let db_start = std::time::Instant::now();
    let mut database = if system_fonts {
        FontDatabase::new_with_bundled_and_system_fonts()
    } else {
        FontDatabase::new_with_bundled_fonts()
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
    let retain_by_use = !used_faces.is_empty()
        && faces.iter().any(|(_, face)| {
            super::font_subsets::face_is_used(&face.family, &face.weight, used_faces)
        });
    let mut skipped = 0usize;
    // Plan only the faces the page can actually use. `FaceSources::plan` deduplicates
    // across the slice it receives and its waves transfer the first candidate of the next
    // faces, so planning the dropped faces made a wave wait for files nobody would paint
    // with (tokio.rs spent 3 s on one 2 KB subset for exactly that reason).
    let mut usable: Vec<LocatedFontFace> = Vec::with_capacity(faces.len());
    for (base_url, face) in faces {
        let out_of_range = used.is_some_and(|used| {
            !used.is_empty()
                && !face.unicode_ranges.is_empty()
                && !super::font_subsets::ranges_intersect(&face.unicode_ranges, used)
        });
        if out_of_range
            || (retain_by_use
                && !super::font_subsets::face_is_used(&face.family, &face.weight, used_faces))
        {
            // CSS Fonts 4 §4.5: the face cannot supply an in-range glyph, or no element
            // selects its weight, so the browser never downloads it. Not a failure, so it
            // is counted apart.
            skipped += 1;
            continue;
        }
        usable.push((base_url.clone(), face.clone()));
    }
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
mod supported_format_tests {
    use crate::webfonts_fetch::is_supported_format;

    #[test]
    fn woff1_is_a_supported_src_format() {
        // #1893: woff-only faces (postgresql.org) must reach the loader, not be discarded.
        assert!(is_supported_format("woff"));
        assert!(is_supported_format("WOFF"));
        assert!(is_supported_format("woff2"));
        assert!(is_supported_format("truetype"));
        assert!(!is_supported_format("unknown-format"));
    }

    #[test]
    fn docs_match_max_web_fonts_constant() {
        let webfonts_src = include_str!("webfonts.rs");
        let expected_line = format!(
            "//! - at most **{}** font faces attempted per render;",
            super::MAX_WEB_FONTS
        );
        assert!(
            webfonts_src.contains(&expected_line),
            "webfonts.rs doc comment must match MAX_WEB_FONTS={}",
            super::MAX_WEB_FONTS
        );
        let lib_src = include_str!("lib.rs");
        let expected_caps = format!("Caps: {} fonts,", super::MAX_WEB_FONTS);
        assert!(
            lib_src.contains(&expected_caps),
            "lib.rs doc comment must match MAX_WEB_FONTS={}",
            super::MAX_WEB_FONTS
        );
    }

    #[test]
    fn docs_match_the_web_font_byte_caps() {
        const MIB: usize = 1024 * 1024;
        let webfonts_src = include_str!("webfonts.rs");
        let per_source = format!(
            "//! - at most **{} MiB** per source (half the page budget);",
            super::MAX_WEB_FONT_BYTES / MIB
        );
        assert!(
            webfonts_src.contains(&per_source),
            "webfonts.rs doc comment must match MAX_WEB_FONT_BYTES={}",
            super::MAX_WEB_FONT_BYTES
        );
        let total = format!(
            "//! - at most **{} MiB** of accepted encoded bytes in total;",
            super::MAX_WEB_FONT_TOTAL_BYTES / MIB
        );
        assert!(
            webfonts_src.contains(&total),
            "webfonts.rs doc comment must match MAX_WEB_FONT_TOTAL_BYTES={}",
            super::MAX_WEB_FONT_TOTAL_BYTES
        );
        let lib_src = include_str!("lib.rs");
        let caps = format!(
            "{} MiB each,\n//!   {} MiB total;",
            super::MAX_WEB_FONT_BYTES / MIB,
            super::MAX_WEB_FONT_TOTAL_BYTES / MIB
        );
        assert!(
            lib_src.contains(&caps),
            "lib.rs doc comment must match the web-font byte caps ({caps})"
        );
    }
}

#[cfg(test)]
mod legacy_variations_tests {
    use crate::webfonts_fetch::face_sources;

    /// The `@font-face` captured verbatim from the stylesheet linked by <https://github.com/>
    /// (`https://github.githubassets.com/assets/marketing-ad382621f67ac457.css`).
    const GITHUB_MONA_SANS: &str = r#"@font-face{font-family:Mona Sans;src:url(MonaSansVF-wdth-wght-opsz-7a868ff47c93bd97.woff2)format("woff2 supports variations"),url(MonaSansVF-wdth-wght-opsz-7a868ff47c93bd97.woff2)format("woff2-variations");font-weight:200 900;font-display:swap;font-synthesis:none;font-feature-settings:"liga" 0}"#;

    fn sources(css: &str) -> Vec<String> {
        let sheet = megi_css::parse_stylesheet(css);
        face_sources(&sheet.font_faces[0])
            .into_iter()
            .map(str::to_string)
            .collect()
    }

    #[test]
    fn github_mona_sans_descriptor_reaches_the_loader() {
        // CSS Fonts 4 §4.3.1: format("woff2-variations") == format(woff2) tech(variations).
        assert_eq!(
            sources(GITHUB_MONA_SANS),
            vec!["MonaSansVF-wdth-wght-opsz-7a868ff47c93bd97.woff2"]
        );
    }

    #[test]
    fn non_standard_format_strings_stay_rejected() {
        // "woff2 supports variations" is absent from the §4.3.1 compatibility table, so it
        // is a parse error for that candidate; Chromium does the same (Blink's
        // `IsSupportedFontFormat` lists only the four `-variations` spellings).
        let quoted =
            r#"@font-face{font-family:F;src:url(f.woff2)format("woff2 supports variations")}"#;
        assert!(sources(quoted).is_empty());
        let quoted = r#"@font-face{font-family:F;src:url(f.woff2)format("zebra")}"#;
        assert!(sources(quoted).is_empty());
    }

    #[test]
    fn unquoted_format_keyword_selects_the_format() {
        // `<font-format>` also accepts bare keywords: `format(woff2)`, and an unknown
        // keyword is a parse error rather than "no hint" (§4.3.1).
        let css = "@font-face{font-family:F;src:url(f.woff2)format(woff2),url(g.otf)format(zebra)}";
        assert_eq!(sources(css), vec!["f.woff2"]);
    }
}

#[cfg(test)]
mod system_fonts_parity_tests {
    use crate::{RenderOptions, Viewport, render_url};

    #[test]
    fn system_fonts_mode_resolves_generic_sans_serif_like_chrome() {
        // CSS Fonts 4 §3.1: `sans-serif` is the platform default family, which Blink on
        // Linux sets to Arial (`sans_serif_font_family`) and fontconfig resolves to
        // Liberation Sans; `system-ui` follows the desktop's own choice (Noto Sans here).
        // Two different platform generics therefore select two different faces, exactly
        // as they do in Chrome.
        let page = |family: &str| {
            format!("data:text/html,<style>body{{font:32px {family}}}</style><p>Handgloves</p>")
        };
        let opts = RenderOptions {
            viewport: Viewport::new(420, 120).expect("viewport"),
            ..RenderOptions::default()
        };
        let system_opts = RenderOptions {
            system_fonts: true,
            ..opts
        };
        let generic = render_url(&page("sans-serif"), &system_opts).expect("system render");
        let named = render_url(&page("Arial"), &system_opts).expect("Arial render");
        let ui = render_url(&page("system-ui"), &system_opts).expect("system-ui render");
        assert!(!generic.png.is_empty() && !ui.png.is_empty(), "valid PNGs");
        // `sans-serif` is defined as the platform default family, so it must rasterize
        // exactly like that named family.
        assert_eq!(
            generic.png, named.png,
            "sans-serif must select the same face as the platform default family"
        );
        // And it must NOT be the desktop UI face: Blink's two platform generics differ.
        assert_ne!(
            generic.png, ui.png,
            "sans-serif and system-ui are distinct platform generics"
        );
    }
}
