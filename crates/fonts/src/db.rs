//! Font discovery/selection database with CSS family fallback.
//!
//! [`FontDatabase`] wraps [`fontdb::Database`] (system fonts + byte/file-loaded
//! fonts) and resolves CSS `font-family` lists with `font-weight`/`font-style`.
//! It also implements the documented last-resort and per-glyph fallback rules
//! used by the rest of Megi.

use std::collections::{BTreeSet, HashMap};
use std::path::Path;
use std::sync::{Arc, Mutex};

use fontdb::{Database, Family, Query, Source, Stretch, Style as DbStyle, Weight};

use crate::error::FontError;
use crate::font::Font;
use crate::types::{FontMetrics, FontRefInfo, FontStyle, GlyphMask, ShapedRun};

mod font_cache;
mod load;
mod query;
mod shape;
mod shape_metrics;

mod fallback;
#[cfg(test)]
mod tests;

/// Generic CSS families. Requesting one of these always falls back to a real
/// face (documented "last-resort" rule) instead of returning `FontNotFound`.
const GENERIC_FAMILIES: &[&str] = &[
    "serif",
    "sans-serif",
    "monospace",
    "cursive",
    "fantasy",
    "system-ui",
    "ui-sans-serif",
    "ui-serif",
    "ui-monospace",
    "emoji",
    "math",
    "fangsong",
];

/// Fontconfig substitution map: common font family names that are not installed on
/// Linux (Verdana, Arial, Helvetica, …) mapped to the face fontconfig would pick.
/// Chrome resolves these via fontconfig; Megi must substitute explicitly because
/// fontdb does not consult fontconfig for named (non-generic) families. Keys are
/// lowercase ASCII.
///
/// Every entry mirrors `fc-match <family>` on a Debian/Ubuntu host (fontconfig's
/// 45-generic/60-latin aliases), which is what Blink asks fontconfig for when the
/// declared family is missing. The metric-compatible substitutions matter: mapping
/// `Times New Roman` to Noto Serif instead of Liberation Serif painted every legacy
/// page 3–5 % wider than Chrome, because Noto Serif is not metric-compatible with
/// Times. Keep this table in sync with `fc-match`, not with taste.
fn fontconfig_substitute(name: &str) -> Option<&'static str> {
    match name {
        "verdana" | "tahoma" | "trebuchet ms" | "calibri" | "segoe ui" | "helvetica neue"
        | "lucida console" | "lucida sans" | "impact" | "monaco" | "menlo" | "arial black" => {
            Some("Noto Sans")
        }
        "arial" => Some("Liberation Sans"),
        // fontconfig aliases Helvetica to the URW clone, whose advance widths match
        // Helvetica; Liberation Sans does not, so it must not stand in for it.
        "helvetica" => Some("Nimbus Sans"),
        "times new roman" => Some("Liberation Serif"),
        "georgia" | "cambria" | "garamond" => Some("Noto Serif"),
        // P052 is fontconfig's URW Palladio (Palatino clone).
        "palatino" | "palatino linotype" => Some("P052"),
        "courier new" => Some("Liberation Mono"),
        "courier" => Some("Nimbus Mono PS"),
        "consolas" => Some("DejaVu Sans Mono"),
        "comic sans ms" => Some("Z003"),
        _ => None,
    }
}

/// Chrome's Linux named-family fallback policy. Blink accepts fontconfig's
/// metric-compatible MS-core aliases only; a generic fontconfig answer (Noto
/// Sans / Noto Serif / Noto Sans Mono, also the answer for Consolas, Palatino,
/// Comic Sans MS, …) is rejected in favour of the UA standard font. Measured in
/// headless Chrome at 10pt: Verdana 302.66px = Times New Roman, but
/// `fc-match Verdana` = Noto Sans at 347.91px. Keep [`fontconfig_substitute`]
/// as the raw map so its host truth stays testable separately.
fn chrome_substitute(name: &str) -> Option<&'static str> {
    match name {
        "arial" | "helvetica" | "times new roman" | "courier new" | "courier" => {
            fontconfig_substitute(name)
        }
        _ => None,
    }
}

/// CSS Fonts 4 §3.1: `system-ui` is the default UI font of the platform, not the
/// `sans-serif` generic. Linux fontconfig (and therefore Chrome) maps it to
/// Noto Sans; keep that first so a system font DB resolves the same face. The
/// remaining names cover other platforms.
const SYSTEM_UI_FALLBACKS: &[&str] = &[
    "Noto Sans",
    "Segoe UI",
    "Helvetica Neue",
    "DejaVu Sans",
    "Liberation Sans",
    "FreeSans",
    "Arial",
];
/// CSS Fonts 4 §3.1: a generic family names a face chosen by the *user agent*,
/// so parity means "the face Chrome would pick", not "the face `fc-match` answers".
/// Blink's Linux defaults are `sans_serif_font_family = "Arial"` and
/// `standard_font_family = "Times New Roman"`; fontconfig then substitutes the
/// metric-compatible Liberation faces when the MS names are absent. Keeping Noto
/// Sans first made every `font-family: sans-serif` page ~15 % wider than Chrome
/// (#live-parity). `system-ui` keeps the platform UI face — a different family.
const SANS_FALLBACKS: &[&str] = &[
    "Arial",
    "Liberation Sans",
    "Helvetica",
    "DejaVu Sans",
    "FreeSans",
    "Noto Sans",
];
const SERIF_FALLBACKS: &[&str] = &[
    "Times New Roman",
    "Liberation Serif",
    "DejaVu Serif",
    "Noto Serif",
    "FreeSerif",
];
const MONO_FALLBACKS: &[&str] = &[
    "DejaVu Sans Mono",
    "Liberation Mono",
    "Noto Sans Mono",
    "FreeMono",
    "Courier New",
];
const CURSIVE_FALLBACKS: &[&str] = &["Comic Sans MS", "DejaVu Sans"];
const FANTASY_FALLBACKS: &[&str] = &["Impact", "DejaVu Sans"];

/// Deterministic names for fontdb's coarse generic families. fontdb 0.24
/// rewrites these from fontconfig aliases inside `load_system_fonts()`; on
/// CachyOS that maps `sans-serif` to "Nimbus Sans Narrow" and `serif` to
/// "Standard Symbols PS", so a CSS list with no installed named family paints
/// a symbol/narrow face (CSS Fonts 4 §5.2). Pinning them keeps generic
/// resolution host-independent while host faces remain available by name.
const GENERIC_SANS_FAMILY: &str = "DejaVu Sans";
const GENERIC_SERIF_FAMILY: &str = "DejaVu Serif";
const GENERIC_MONOSPACE_FAMILY: &str = "DejaVu Sans Mono";
const GENERIC_CURSIVE_FAMILY: &str = "Comic Sans MS";
const GENERIC_FANTASY_FAMILY: &str = "Impact";

/// Maximum number of same-weight faces added to the per-glyph fallback chain
/// when the requested family list has a single entry.
const MAX_EXTRA_FALLBACKS: usize = 8;

/// Maximum number of faces loaded via `load_font_data` / `load_font_data_family` (#497).
const MAX_LOADED_FONT_FACES: usize = 256;

/// Maximum aggregate bytes loaded via `load_font_data` / `load_font_data_family` (#497).
const MAX_LOADED_FONT_BYTES: usize = 64 * 1024 * 1024;

fn fnv1a_64(bytes: &[u8]) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325u64;
    for &byte in bytes {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    hash
}

fn style_cache_key(style: FontStyle) -> u8 {
    match style {
        FontStyle::Normal => 0,
        FontStyle::Italic => 1,
        FontStyle::Oblique => 2,
    }
}

fn is_combining_mark(ch: char) -> bool {
    matches!(
        ch as u32,
        0x0300..=0x036F
            | 0x0483..=0x0489
            | 0x0591..=0x05BD
            | 0x05BF
            | 0x05C1..=0x05C2
            | 0x05C4..=0x05C5
            | 0x05C7
            | 0x0610..=0x061A
            | 0x064B..=0x065F
            | 0x0670
            | 0x06D6..=0x06DC
            | 0x06DF..=0x06E4
            | 0x06E7..=0x06E8
            | 0x06EA..=0x06ED
            | 0x0900..=0x0903
            | 0x093A..=0x094F
            | 0x0951..=0x0957
            | 0x0962..=0x0963
            | 0x1AB0..=0x1AFF
            | 0x1DC0..=0x1DFF
            | 0x20D0..=0x20FF
            | 0xFE00..=0xFE0F
            | 0xFE20..=0xFE2F
            | 0xE0100..=0xE01EF
    )
}

/// A face registered under a CSS `@font-face` family alias.
///
/// `unicode_ranges` is the parsed `unicode-range` descriptor of the same rule
/// (CSS Fonts 4 §4.5); an empty slice means the face covers every codepoint.
#[derive(Clone, Debug)]
pub(crate) struct AliasFace {
    pub(crate) id: fontdb::ID,
    pub(crate) unicode_ranges: Arc<[(u32, u32)]>,
}

/// The `unicode-range` value for the initial descriptor `U+0-10FFFF`: the face
/// covers every codepoint (used when the descriptor is absent or invalid).
pub(crate) fn all_codepoints() -> Arc<[(u32, u32)]> {
    Arc::from([])
}

/// A database of system and explicitly loaded font faces.
///
/// # Selection contract
/// - `families` is a CSS `font-family` list in priority order; unknown names are
///   skipped and the next entry is tried.
/// - Generic families (`sans-serif`, `serif`, `monospace`, …) expand to the OS
///   default first and then to a list of common free families (DejaVu,
///   Liberation, Noto, …). If nothing matches, the database falls back to any
///   available face (documented last resort) instead of failing.
/// - An explicitly unknown family list with no generic entry returns
///   [`FontError::FontNotFound`] (controlled error, no panic).
/// - Per-glyph fallback: when the primary face lacks a glyph, the remaining
///   requested families (and, best effort, other same-weight faces) are tried in
///   order.
///
/// The database is `Send + Sync`; the internal byte cache is behind a `Mutex`.
type FallbackChainKey = (Vec<String>, u16, u8);
type FallbackChainMap = HashMap<FallbackChainKey, Arc<Vec<Font>>>;

/// `(font bytes pointer, face index, char)` → `(glyph id, advance units)`.
///
/// `None` records that the face has no glyph for the character, so later
/// measurements skip it without parsing the face again.
pub(crate) type GlyphMetricCache = HashMap<(usize, u32, char), Option<(u16, u16)>>;

/// Last resolved fallback chain, matched against the incoming family list without
/// allocating the lowercased `FallbackChainKey` on every text measurement.
pub(crate) struct LastFallbackChain {
    pub(crate) families: Vec<String>,
    pub(crate) weight: u16,
    pub(crate) style: FontStyle,
    pub(crate) chain: Arc<Vec<Font>>,
}

pub struct FontDatabase {
    db: Database,
    cache: Mutex<HashMap<fontdb::ID, Arc<Vec<u8>>>>,
    fallback_cache: Mutex<FallbackChainMap>,
    /// One-entry fast path for the fallback chain (most page text reuses one family).
    last_chain: Mutex<Option<LastFallbackChain>>,
    /// Per-face glyph advances. Parsing `ttf_parser::Face` per measured word made
    /// 5k unique table-cell words cost 168 ms; faces are immutable, so the mapping
    /// from a character to `(glyph id, advance)` is stable for the database lifetime.
    glyph_cache: Mutex<GlyphMetricCache>,
    order: Vec<fontdb::ID>,
    /// CSS `@font-face` family aliases (lowercased) → faces registered under that name,
    /// regardless of the families in the font's own `name` table. Each entry keeps the
    /// rule's `unicode-range` so selection can filter faces per codepoint.
    aliases: HashMap<String, Vec<AliasFace>>,
    /// Content-dedup map: `(byte_len, fnv1a_64)` → registered `fontdb::ID` lists (#497).
    loaded_hashes: HashMap<(usize, u64), Vec<Vec<fontdb::ID>>>,
    loaded_bytes: usize,
    loaded_faces: usize,
    system_loaded: bool,
    allow_system_fallback: bool,
}

impl std::fmt::Debug for FontDatabase {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("FontDatabase")
            .field("faces", &self.order.len())
            .field("system_loaded", &self.system_loaded)
            .finish()
    }
}

impl Default for FontDatabase {
    fn default() -> Self {
        Self::new()
    }
}

/// Bundled deterministic fonts used for reproducible rendering and tests:
/// `(file_name, bytes)` for DejaVu Sans regular + bold (Bitstream Vera / DejaVu
/// license in `assets/LICENSE-DejaVu.txt`).
pub const BUNDLED_FONTS: &[(&str, &[u8])] = &[
    ("DejaVuSans.ttf", include_bytes!("../assets/DejaVuSans.ttf")),
    (
        "DejaVuSans-Bold.ttf",
        include_bytes!("../assets/DejaVuSans-Bold.ttf"),
    ),
    // Chromium's Linux standard font is "Times New Roman", which fontconfig
    // resolves to Liberation Serif; the CSS initial `font-family` therefore asks
    // for a serif face on every page that authors no typography. Bundled-only
    // renders used to answer with the sans last resort, which is measurably wider
    // and wrong for exactly those legacy pages (the HN visual-parity gate exists
    // for that regression). Liberation Serif is metric-compatible with Times New
    // Roman and is what a system-fonts render picks anyway (#parity).
    (
        "LiberationSerif-Regular.ttf",
        include_bytes!("../assets/LiberationSerif-Regular.ttf"),
    ),
    (
        "LiberationSerif-Bold.ttf",
        include_bytes!("../assets/LiberationSerif-Bold.ttf"),
    ),
    // Chrome's Linux `sans-serif` is Arial, substituted by fontconfig with the
    // metric-compatible Liberation Sans; without it the bundled generic fell
    // through to DejaVu Sans, which is measurably wider (#live-parity).
    (
        "LiberationSans-Regular.ttf",
        include_bytes!("../assets/LiberationSans-Regular.ttf"),
    ),
    (
        "LiberationSans-Bold.ttf",
        include_bytes!("../assets/LiberationSans-Bold.ttf"),
    ),
    // Chrome's Linux `monospace` is DejaVu Sans Mono; without a bundled face the
    // `pre`/`code` UA style degraded to the proportional sans last resort, so code
    // blocks on documentation pages were painted in the wrong font class.
    (
        "DejaVuSansMono.ttf",
        include_bytes!("../assets/DejaVuSansMono.ttf"),
    ),
    (
        "DejaVuSansMono-Bold.ttf",
        include_bytes!("../assets/DejaVuSansMono-Bold.ttf"),
    ),
];

/// Internal marker prepended to family names that were quoted in the source. Quoted
/// names are always literal family names, never generic keywords (#1239); the marker
/// keeps that distinction through the `&[&str]` font-database API.
const QUOTED_FAMILY_PREFIX: &str = "\u{1}";

/// Returns the literal name of a possibly marked family string.
fn unmark_family(name: &str) -> &str {
    name.strip_prefix(QUOTED_FAMILY_PREFIX).unwrap_or(name)
}

/// Lazily-loaded system font database used for per-glyph fallback scripts
/// (CJK, Arabic, emoji). Shared by the fallback scan and by `font_by_ref`, so a
/// face selected during shaping can be rebuilt during rasterization (#1977).
pub(crate) fn system_fallback_db() -> &'static FontDatabase {
    static SYSTEM_FALLBACK_DB: std::sync::OnceLock<FontDatabase> = std::sync::OnceLock::new();
    SYSTEM_FALLBACK_DB.get_or_init(FontDatabase::from_system)
}

/// Blink's UA default for an exhausted list of named families is
/// `standard_font_family` = "Times New Roman" (Liberation Serif via fontconfig),
/// not the `sans-serif` generic. CSS Fonts 3 §5.2. Call this **before**
/// [`ensure_generic_fallback`] so an author-supplied generic still wins; quoted
/// names are left alone because they are literal family names (#1239).
pub fn ensure_chrome_default_fallback(families: &mut Vec<String>) {
    let needs_default = !families.is_empty()
        && families.iter().all(|name| {
            !name.starts_with(QUOTED_FAMILY_PREFIX) && {
                let keyword = unmark_family(name).to_ascii_lowercase();
                !GENERIC_FAMILIES.contains(&keyword.as_str())
                    && chrome_substitute(&keyword).is_none()
            }
        });
    if needs_default {
        families.push("Times New Roman".to_owned());
    }
}

/// Appends the default generic family when a CSS `font-family` list has none.
///
/// CSS Fonts 3 §5.2 requires the UA to fall back to its default font when none
/// of the requested families is available. The low-level
/// [`crate::FontDatabase::font`] keeps returning `FontNotFound` for callers that
/// need a controlled error, but browser layers (layout measurement and text
/// rasterization) must always resolve to a real face: otherwise an unavailable
/// explicit family such as `Arial` degrades to the historical 8×8 bitmap stub,
/// which has uppercase-only glyphs and no digits (#1976).
pub fn ensure_generic_fallback(families: &mut Vec<String>) {
    let has_generic = families.iter().any(|name| {
        !name.starts_with(QUOTED_FAMILY_PREFIX)
            && GENERIC_FAMILIES.contains(&unmark_family(name).to_ascii_lowercase().as_str())
    });
    if !has_generic {
        families.push("sans-serif".to_owned());
    }
}

pub fn parse_font_families(font_family: &str) -> Vec<String> {
    const MAX_FAMILIES: usize = 256;
    const MAX_ENTRY_LEN: usize = 256;
    // Split on top-level commas, respecting quoted strings.
    let mut parts: Vec<String> = Vec::new();
    let mut current = String::new();
    let mut in_single = false;
    let mut in_double = false;
    let mut escaped = false;
    for ch in font_family.chars() {
        if escaped {
            current.push(ch);
            escaped = false;
            continue;
        }
        if in_single {
            current.push(ch);
            if ch == '\\' {
                escaped = true;
            } else if ch == '\'' {
                in_single = false;
            }
            continue;
        }
        if in_double {
            current.push(ch);
            if ch == '\\' {
                escaped = true;
            } else if ch == '"' {
                in_double = false;
            }
            continue;
        }
        match ch {
            '\'' => {
                in_single = true;
                current.push(ch);
            }
            '"' => {
                in_double = true;
                current.push(ch);
            }
            ',' => {
                parts.push(current.clone());
                current.clear();
            }
            _ => current.push(ch),
        }
    }
    if !current.trim().is_empty() {
        parts.push(current);
    }
    let mut families = Vec::new();
    for part in parts {
        if families.len() >= MAX_FAMILIES {
            break;
        }
        let trimmed = part.trim();
        // Strip at most one matched quote pair (CSS Fonts 3); mismatched quotes
        // are kept literal instead of being trimmed away (#605).
        let was_quoted = trimmed.len() >= 2
            && ((trimmed.starts_with('\'') && trimmed.ends_with('\''))
                || (trimmed.starts_with('"') && trimmed.ends_with('"')));
        let trimmed = if was_quoted {
            &trimmed[1..trimmed.len() - 1]
        } else {
            trimmed
        };
        let trimmed = trimmed.trim();
        if !trimmed.is_empty() {
            // Unescape CSS backslash sequences (e.g. \" -> ").
            let mut unescaped = String::with_capacity(trimmed.len());
            let mut chars = trimmed.chars();
            while let Some(ch) = chars.next() {
                if ch == '\\' {
                    if let Some(next) = chars.next() {
                        unescaped.push(next);
                    } else {
                        // Trailing backslash: keep it.
                        unescaped.push(ch);
                    }
                } else {
                    unescaped.push(ch);
                }
            }
            let name = if unescaped.len() > MAX_ENTRY_LEN {
                // Truncate on a char boundary to avoid panicking on multi-byte
                // code points straddling the cap (#1228).
                let mut end = MAX_ENTRY_LEN;
                while end > 0 && !unescaped.is_char_boundary(end) {
                    end -= 1;
                }
                &unescaped[..end]
            } else {
                &unescaped
            };
            // Mark quoted names so generic-keyword detection skips them (#1239).
            families.push(if was_quoted {
                format!("{QUOTED_FAMILY_PREFIX}{name}")
            } else {
                name.to_string()
            });
        }
    }
    if families.is_empty() {
        families.push("sans-serif".to_string());
    }
    families
}
