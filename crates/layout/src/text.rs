//! Real font metrics and text measurement for layout, backed by `crates/fonts`.
//!
//! [`FontTextMeasurer`] is the production [`TextMeasurer`] implementation: it
//! resolves the CSS `font-family` list, `font-weight` and `font-style` against a
//! [`megi_fonts::FontDatabase`] and returns real OpenType metrics (ascent, descent,
//! line gap, x-height) and `hmtx` advances in CSS pixels.
//!
//! The deterministic [`DefaultTextMeasurer`]
//! remains available for tests and as a last-resort fallback when the font
//! database cannot resolve a face. The `measure_text_styled` /
//! `font_metrics_styled` trait methods default to the unstyled behaviour, so
//! custom measurers keep working unchanged.

use std::collections::HashMap;
use std::hash::{BuildHasherDefault, Hasher};
use std::sync::Mutex;

use megi_css::{ComputedStyle, FontStyle};
use megi_fonts::FontDatabase;

use crate::inline::{DefaultTextMeasurer, FontMetrics, TextMeasurer};

/// [`TextMeasurer`] that uses the real typographic engine in `crates/fonts`.
///
/// Create it once per layout pass (it owns a [`FontDatabase`]):
///
/// ```no_run
/// use megi_layout::{FontTextMeasurer, Rect, layout_document_with_measurer};
/// # use std::collections::HashMap;
/// # use megi_core::{Document, NodeId};
/// # use megi_css::ComputedStyle;
/// # fn main() -> Result<(), megi_fonts::FontError> {
/// let measurer = FontTextMeasurer::bundled()?;
/// # let doc = Document::new();
/// # let styles: HashMap<NodeId, ComputedStyle> = HashMap::new();
/// // let root = layout_document_with_measurer(&doc, &styles, Rect::new(0.0, 0.0, 800.0, 600.0), &measurer);
/// # Ok(()) }
/// ```
pub struct FontTextMeasurer {
    database: FontDatabase,
    /// Per-measurer memoisation. The database is immutable for the lifetime of the
    /// measurer, so cached advances/metrics/family parses stay valid as long as the
    /// measurer lives (typically one layout/render pass).
    cache: Mutex<MeasurerCache>,
}

/// Maximum total text bytes kept in the advance cache before it is cleared.
const MAX_ADVANCE_CACHE_BYTES: usize = 4 * 1024 * 1024;
/// Maximum parsed CSS font-family strings retained in the measurer cache (#416).
const MAX_FAMILY_CACHE_ENTRIES: usize = 512;
/// Maximum distinct font-family metrics buckets retained in the measurer cache (#416).
const MAX_METRICS_CACHE_ENTRIES: usize = 1024;
/// Maximum style signatures kept per font-family key in the metrics cache (#416).
const MAX_METRICS_ENTRIES_PER_FAMILY: usize = 32;

/// One cached font-metrics result (keyed by the CSS style fields that affect it).
#[derive(Clone, Copy)]
struct MetricsEntry {
    font_size: u32,
    line_height: Option<u32>,
    weight: u16,
    italic: bool,
    metrics: FontMetrics,
}

/// One cached text advance (keyed by text + font family + style fields that affect it).
#[derive(Clone, Copy)]
struct AdvanceEntry {
    family_id: u64,
    font_size: u32,
    weight: u16,
    italic: bool,
    width: f32,
}

/// FxHash-style hasher (rotate-xor-multiply over machine-word chunks) for
/// the measurer memo tables. The default SipHash costs more per lookup than
/// the short word/family keys being hashed on the IFC hot path (one lookup
/// per measured word); bucket placement only affects lookup speed here —
/// every map is still verified by key equality on hits, so results are
/// identical, only faster to find.
#[derive(Default)]
struct FxHasher {
    hash: u64,
}

impl FxHasher {
    #[inline]
    fn add(&mut self, word: u64) {
        self.hash = (self.hash.rotate_left(5) ^ word).wrapping_mul(0x517c_c1b7_2722_0a95);
    }
}

impl Hasher for FxHasher {
    #[inline]
    fn finish(&self) -> u64 {
        self.hash
    }

    #[inline]
    fn write(&mut self, bytes: &[u8]) {
        let (chunks, remainder) = bytes.as_chunks::<8>();
        for chunk in chunks {
            self.add(u64::from_le_bytes(*chunk));
        }
        if !remainder.is_empty() {
            let mut tail = [0u8; 8];
            tail[..remainder.len()].copy_from_slice(remainder);
            self.add(u64::from_le_bytes(tail));
        }
    }

    #[inline]
    fn write_u8(&mut self, n: u8) {
        self.add(u64::from(n));
    }

    #[inline]
    fn write_u32(&mut self, n: u32) {
        self.add(u64::from(n));
    }

    #[inline]
    fn write_u64(&mut self, n: u64) {
        self.add(n);
    }

    #[inline]
    fn write_usize(&mut self, n: usize) {
        self.add(n as u64);
    }
}

type FxBuildHasher = BuildHasherDefault<FxHasher>;

/// Memoisation tables for [`FontTextMeasurer`].
#[derive(Default)]
struct MeasurerCache {
    /// Interned family ID + parsed CSS family lists, keyed by `font-family` string.
    families: HashMap<String, (u64, Vec<String>), FxBuildHasher>,
    /// Monotonic counter so evicted family entries never collide with older advance entries.
    next_family_id: u64,
    /// Metrics per family string; the inner list has one entry per style signature.
    metrics: HashMap<String, Vec<MetricsEntry>, FxBuildHasher>,
    /// Advances per text; the inner list has one entry per (family, style) signature.
    advances: HashMap<String, Vec<AdvanceEntry>, FxBuildHasher>,
    /// Total `String` bytes currently stored as advance-cache keys.
    advance_bytes: usize,
    /// Last family lookup, compared by `==` before hashing the (often long) stack.
    last_family: Option<(String, u64)>,
    /// Last metrics result for the hotter one-style-per-page path.
    last_metrics: Option<(String, MetricsEntry)>,
}

impl MeasurerCache {
    fn ensure_family(&mut self, font_family: &str) -> u64 {
        if let Some((last, id)) = &self.last_family
            && last == font_family
        {
            return *id;
        }
        if let Some(&(id, _)) = self.families.get(font_family) {
            // One allocation per family switch, not per measurement.
            self.last_family = Some((font_family.to_owned(), id));
            return id;
        }
        if self.families.len() >= MAX_FAMILY_CACHE_ENTRIES {
            self.families.clear();
            self.advances.clear();
            self.advance_bytes = 0;
            self.last_family = None;
        }
        let id = self.next_family_id;
        self.next_family_id = self.next_family_id.wrapping_add(1);
        let parsed = FontTextMeasurer::families(font_family);
        self.families.insert(font_family.to_owned(), (id, parsed));
        self.last_family = Some((font_family.to_owned(), id));
        id
    }
}

impl FontTextMeasurer {
    /// Creates a measurer backed by the deterministic bundled fonts
    /// (`crates/fonts/assets/DejaVuSans*.ttf`), independent of system fonts.
    pub fn bundled() -> Result<Self, megi_fonts::FontError> {
        Ok(Self {
            database: FontDatabase::load_bundled()?,
            cache: Mutex::new(MeasurerCache::default()),
        })
    }

    /// Creates a measurer from an existing font database (system fonts or custom).
    pub fn from_database(database: FontDatabase) -> Self {
        Self {
            database,
            cache: Mutex::new(MeasurerCache::default()),
        }
    }

    /// Read-only access to the underlying database (paint uses it for shaping).
    pub fn database(&self) -> &FontDatabase {
        &self.database
    }

    /// Resolves a CSS family value into the owned family-name list used by `fonts`.
    fn families(font_family: &str) -> Vec<String> {
        let mut families = megi_fonts::db::parse_font_families(font_family);
        megi_fonts::db::ensure_chrome_default_fallback(&mut families);
        megi_fonts::db::ensure_generic_fallback(&mut families);
        families
    }

    fn weight_and_italic(weight: u16, italic: bool) -> (u16, megi_fonts::FontStyle) {
        (
            weight,
            if italic {
                megi_fonts::FontStyle::Italic
            } else {
                megi_fonts::FontStyle::Normal
            },
        )
    }
}

/// True when a CSS computed style asks for a slanted face.
pub(crate) fn style_is_italic(style: &ComputedStyle) -> bool {
    matches!(style.font_style, FontStyle::Italic | FontStyle::Oblique)
}

/// Shared text measurement using an immutable font database and caller-supplied cache.
fn measure_text_with_db(
    database: &FontDatabase,
    cache_mutex: &Mutex<MeasurerCache>,
    text: &str,
    font_family: &str,
    font_size: f32,
    font_weight: u16,
    font_italic: bool,
) -> f32 {
    let mut cache = cache_mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let family_id = cache.ensure_family(font_family);
    let size_bits = font_size.to_bits();
    if let Some(entries) = cache.advances.get(text)
        && let Some(entry) = entries.iter().find(|entry| {
            entry.family_id == family_id
                && entry.font_size == size_bits
                && entry.weight == font_weight
                && entry.italic == font_italic
        })
    {
        return entry.width;
    }
    let families = &cache.families[font_family].1;
    let family_refs: Vec<&str> = families.iter().map(String::as_str).collect();
    let (weight, style) = FontTextMeasurer::weight_and_italic(font_weight, font_italic);
    let width = match database.measure_text(&family_refs, weight, style, font_size, text) {
        Ok(width) if width.is_finite() && width >= 0.0 => width,
        _ => DefaultTextMeasurer.measure_text(text, font_family, font_size),
    };
    if cache.advance_bytes + text.len() > MAX_ADVANCE_CACHE_BYTES {
        cache.advances.clear();
        cache.advance_bytes = 0;
    }
    let entry = AdvanceEntry {
        family_id,
        font_size: size_bits,
        weight: font_weight,
        italic: font_italic,
        width,
    };
    match cache.advances.get_mut(text) {
        Some(entries) => entries.push(entry),
        None => {
            cache.advance_bytes += text.len();
            cache.advances.insert(text.to_owned(), vec![entry]);
        }
    }
    width
}

/// Shared font metrics lookup using an immutable font database and caller-supplied cache.
fn font_metrics_with_db(
    database: &FontDatabase,
    cache_mutex: &Mutex<MeasurerCache>,
    font_family: &str,
    font_size: f32,
    computed_line_height: Option<f32>,
    font_weight: u16,
    font_italic: bool,
) -> FontMetrics {
    let mut cache = cache_mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let size_bits = font_size.to_bits();
    let line_height_bits = computed_line_height.map(f32::to_bits);
    if let Some((last, entry)) = &cache.last_metrics
        && last == font_family
        && entry.font_size == size_bits
        && entry.line_height == line_height_bits
        && entry.weight == font_weight
        && entry.italic == font_italic
    {
        return entry.metrics;
    }
    if let Some(entries) = cache.metrics.get(font_family)
        && let Some(entry) = entries.iter().find(|entry| {
            entry.font_size == size_bits
                && entry.line_height == line_height_bits
                && entry.weight == font_weight
                && entry.italic == font_italic
        })
    {
        let entry = *entry;
        let metrics = entry.metrics;
        cache.last_metrics = Some((font_family.to_owned(), entry));
        return metrics;
    }
    cache.ensure_family(font_family);
    let families = &cache.families[font_family].1;
    let family_refs: Vec<&str> = families.iter().map(String::as_str).collect();
    let (weight, style) = FontTextMeasurer::weight_and_italic(font_weight, font_italic);
    let metrics = match database.metrics(&family_refs, weight, style, font_size) {
        Ok(metrics) => FontMetrics {
            font_size,
            ascent: metrics.ascent,
            descent: metrics.descent,
            x_height: metrics.x_height,
            line_height: computed_line_height.unwrap_or_else(|| metrics.line_height()),
            // #2369: same face selection as the metrics above; the lookup only runs on
            // a metrics-cache miss, so the extra face parse is amortised.
            text_decoration: database
                .text_decoration_metrics(&family_refs, weight, style)
                .ok()
                .flatten(),
        },
        _ => DefaultTextMeasurer.font_metrics(font_family, font_size, computed_line_height),
    };
    let entry = MetricsEntry {
        font_size: size_bits,
        line_height: line_height_bits,
        weight: font_weight,
        italic: font_italic,
        metrics,
    };
    if !cache.metrics.contains_key(font_family) && cache.metrics.len() >= MAX_METRICS_CACHE_ENTRIES
    {
        cache.metrics.clear();
    }
    let bucket = cache.metrics.entry(font_family.to_owned()).or_default();
    if bucket.len() >= MAX_METRICS_ENTRIES_PER_FAMILY {
        bucket.clear();
    }
    bucket.push(entry);
    cache.last_metrics = Some((font_family.to_owned(), entry));
    metrics
}

struct WorkerFontMeasurer<'a> {
    database: &'a FontDatabase,
    cache: Mutex<MeasurerCache>,
}

impl TextMeasurer for WorkerFontMeasurer<'_> {
    fn measure_text(&self, text: &str, font_family: &str, font_size: f32) -> f32 {
        self.measure_text_styled(text, font_family, font_size, 400, false)
    }

    fn font_metrics(
        &self,
        font_family: &str,
        font_size: f32,
        computed_line_height: Option<f32>,
    ) -> FontMetrics {
        self.font_metrics_styled(font_family, font_size, computed_line_height, 400, false)
    }

    fn measure_text_styled(
        &self,
        text: &str,
        font_family: &str,
        font_size: f32,
        font_weight: u16,
        font_italic: bool,
    ) -> f32 {
        measure_text_with_db(
            self.database,
            &self.cache,
            text,
            font_family,
            font_size,
            font_weight,
            font_italic,
        )
    }

    fn font_metrics_styled(
        &self,
        font_family: &str,
        font_size: f32,
        computed_line_height: Option<f32>,
        font_weight: u16,
        font_italic: bool,
    ) -> FontMetrics {
        font_metrics_with_db(
            self.database,
            &self.cache,
            font_family,
            font_size,
            computed_line_height,
            font_weight,
            font_italic,
        )
    }
}

impl TextMeasurer for FontTextMeasurer {
    fn measure_text(&self, text: &str, font_family: &str, font_size: f32) -> f32 {
        self.measure_text_styled(text, font_family, font_size, 400, false)
    }

    fn font_metrics(
        &self,
        font_family: &str,
        font_size: f32,
        computed_line_height: Option<f32>,
    ) -> FontMetrics {
        self.font_metrics_styled(font_family, font_size, computed_line_height, 400, false)
    }

    fn worker_measurer(&self) -> Option<Box<dyn TextMeasurer + '_>> {
        Some(Box::new(WorkerFontMeasurer {
            database: &self.database,
            cache: Mutex::new(MeasurerCache::default()),
        }))
    }

    fn measure_text_styled(
        &self,
        text: &str,
        font_family: &str,
        font_size: f32,
        font_weight: u16,
        font_italic: bool,
    ) -> f32 {
        measure_text_with_db(
            &self.database,
            &self.cache,
            text,
            font_family,
            font_size,
            font_weight,
            font_italic,
        )
    }

    fn font_metrics_styled(
        &self,
        font_family: &str,
        font_size: f32,
        computed_line_height: Option<f32>,
        font_weight: u16,
        font_italic: bool,
    ) -> FontMetrics {
        font_metrics_with_db(
            &self.database,
            &self.cache,
            font_family,
            font_size,
            computed_line_height,
            font_weight,
            font_italic,
        )
    }
}

impl std::fmt::Debug for FontTextMeasurer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("FontTextMeasurer")
            .field("faces", &self.database.len())
            .finish()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn caches_stay_bounded_across_many_families_and_sizes() {
        let measurer = FontTextMeasurer::bundled().expect("bundled fonts");
        for i in 0..(MAX_METRICS_CACHE_ENTRIES + 64) {
            let fam = format!("MissingFamily{i}, sans-serif");
            let _ = measurer.font_metrics(&fam, 16.0, None);
            let _ = measurer.measure_text("x", &fam, 16.0);
        }
        for i in 0..(MAX_METRICS_ENTRIES_PER_FAMILY + 16) {
            let _ = measurer.font_metrics("sans-serif", 10.0 + i as f32, None);
        }

        let cache = measurer.cache.lock().expect("lock cache");
        assert!(cache.families.len() <= MAX_FAMILY_CACHE_ENTRIES);
        assert!(cache.metrics.len() <= MAX_METRICS_CACHE_ENTRIES);
        assert!(
            cache
                .metrics
                .values()
                .all(|bucket| bucket.len() <= MAX_METRICS_ENTRIES_PER_FAMILY)
        );
    }

    #[test]
    fn advance_cache_distinguishes_font_families() {
        let regular = include_bytes!("../../fonts/assets/DejaVuSans.ttf").to_vec();
        let bold = include_bytes!("../../fonts/assets/DejaVuSans-Bold.ttf").to_vec();
        let mut db = FontDatabase::new();
        db.load_font_data_family("AliasReg", regular.clone())
            .expect("load AliasReg");
        db.load_font_data_family("AliasBold", bold.clone())
            .expect("load AliasBold");

        let mut control_db = FontDatabase::new();
        control_db
            .load_font_data_family("AliasBold", bold)
            .expect("load control AliasBold");
        let control = FontTextMeasurer::from_database(control_db);
        let control_bold = control.measure_text_styled("Hello", "AliasBold", 16.0, 400, false);

        let measurer = FontTextMeasurer::from_database(db);
        let reg_width = measurer.measure_text_styled("Hello", "AliasReg", 16.0, 400, false);
        let bold_width = measurer.measure_text_styled("Hello", "AliasBold", 16.0, 400, false);

        assert!(
            (reg_width - bold_width).abs() > 0.5,
            "different font families must yield different advances: reg={reg_width}, bold={bold_width}"
        );
        assert!(
            (bold_width - control_bold).abs() < 1e-4,
            "AliasBold width {bold_width} must match control {control_bold}"
        );
    }
}
