//! Bounded-parallel fetching of `@font-face` sources (Phase 6).
//!
//! CSS Fonts 4 §4.3.3 makes the `src` list of a `@font-face` a *candidate* list: the
//! order decides which resource the face ends up with, not when its transfer completes.
//! A page therefore fetches its candidates through [`ResourceLoader::load_many_checked`],
//! which batches the requests with `megi-net`'s own `MAX_BATCH_CONCURRENCY` workers, while
//! the caller keeps walking the faces in declaration order. The registry — and therefore
//! the painted bytes — does not depend on the transfer schedule.
//!
//! The caller asks for candidate `n` of face `f`; this module fetches that candidate *plus*
//! the first not-yet-requested candidate of the faces ahead of it, up to
//! `MAX_BATCH_CONCURRENCY` requests, and hands back the one that was asked for. Candidates
//! are requested strictly in the order they are needed (a `src` fallback is only fetched
//! after the previous candidate failed), so the set of transfers is the same as the
//! one-at-a-time loop this replaces.

use std::collections::HashSet;
use std::sync::Arc;

use megi_css::FontFaceRule;
use megi_net::csp::ContentSecurityPolicy;
use megi_net::{LoadError, MAX_BATCH_CONCURRENCY, Resource, ResourceLoader, Scheme, Url};

/// A `@font-face` rule paired with the base URL of the stylesheet that declared it.
pub type LocatedFontFace = (Url, FontFaceRule);

/// Base format of an authored `format()` value, or `None` when the engine cannot decode it.
///
/// CSS Fonts 4 §4.3.1 lists the accepted `<font-format>` keywords and, for compatibility,
/// the quoted strings that stand for them; the four `-variations` spellings are defined as
/// `<format> tech(variations)`, so they decode exactly like their base format here because
/// the sfnt/WOFF2 decoder already accepts variable fonts. Anything else (including the
/// non-standard `"woff2 supports variations"`) is a parse error for that candidate, which is
/// how Chromium behaves too (`IsSupportedFontFormat` in `at_rule_descriptor_parser.cc`
/// enumerates only the four `-variations` spellings).
fn base_format(format: &str) -> Option<&'static str> {
    const FORMATS: [(&str, &str); 10] = [
        ("woff2", "woff2"),
        ("woff2-variations", "woff2"),
        ("woff", "woff"),
        ("woff-variations", "woff"),
        ("truetype", "truetype"),
        ("truetype-variations", "truetype"),
        ("opentype", "opentype"),
        ("opentype-variations", "opentype"),
        ("ttf", "truetype"),
        ("otf", "opentype"),
    ];
    // An absent `format()` is not a hint: the decoder sniffs the bytes (§4.3.3).
    if format.is_empty() {
        return Some("");
    }
    FORMATS
        .iter()
        .find(|(name, _)| format.eq_ignore_ascii_case(name))
        .map(|(_, base)| *base)
}

/// Whether a `format()` value names a format the engine can decode (or no hint at all).
pub(crate) fn is_supported_format(format: &str) -> bool {
    base_format(format).is_some()
}

/// Whether a `format()` value names WOFF2 (including the legacy `woff2-variations` spelling).
fn base_format_is_woff2(format: &str) -> bool {
    base_format(format) == Some("woff2")
}

/// Candidate sources for one `@font-face`, in the order they must be tried.
///
/// WOFF2 comes first (smallest transfer), then WOFF1, then the remaining supported formats in authored
/// order. Trying the alternatives matters: a broken or rejected WOFF2 used to kill the whole
/// face even when a `truetype` fallback was declared right after it (#665).
pub(crate) fn face_sources(face: &FontFaceRule) -> Vec<&str> {
    let woff2 = face
        .sources
        .iter()
        .filter(|(_, format)| base_format_is_woff2(format))
        .map(|(url, _)| url.as_str());
    let rest = face
        .sources
        .iter()
        .filter(|(_, format)| !base_format_is_woff2(format) && is_supported_format(format))
        .map(|(url, _)| url.as_str());
    woff2.chain(rest).collect()
}

/// One candidate source of a `@font-face`, after URL resolution and policy checks.
enum PlannedSource {
    /// Reaches the loader: counts toward the page's `max_web_fonts` budget.
    Fetch(Url),
    /// Rejected before any request; carries the warning it must produce.
    Skip(String),
    /// Same file *and* descriptors as an earlier candidate: ignored silently (#665).
    Duplicate,
}

/// A `@font-face` and its candidates, in the order they must be tried.
struct PlannedFace {
    family: String,
    sources: Vec<PlannedSource>,
}

/// What one candidate source produced.
pub(crate) enum Fetched {
    /// Encoded byte count plus the decoded sfnt bytes.
    Ready { encoded: usize, sfnt: Vec<u8> },
    /// The candidate cannot be used; carries the warning it must produce.
    Rejected(String),
}

/// The candidate the caller is about to consume.
pub(crate) enum Candidate<'a> {
    /// Needs a request; the caller counts the attempt before [`FaceSources::fetch`].
    Fetch,
    /// Ignored with this warning.
    Warning(&'a str),
    /// Ignored silently: duplicate source for the same descriptors.
    Duplicate,
}

/// The byte caps the caller applies.
///
/// These mirror the page's `WebFontLimits`; the attempt cap lives in [`Allowance`] because the
/// caller owns the counting and this layer only spends it.
#[derive(Clone, Copy)]
pub(crate) struct ByteCaps {
    /// Maximum encoded bytes accepted for a single file.
    pub per_source: usize,
    /// Maximum encoded bytes accepted for the whole page (used in the warning text).
    pub page_total: usize,
}

/// What the caller may still spend on this render.
#[derive(Clone, Copy)]
pub(crate) struct Allowance {
    /// Attempts left under the page's `max_web_fonts` budget.
    pub attempts_left: usize,
    /// Encoded bytes left under the page's `max_total_web_font_bytes` budget.
    pub bytes_left: usize,
}

/// The candidates of every face of one page plus the results fetched so far.
pub(crate) struct FaceSources {
    planned: Vec<PlannedFace>,
    /// `slots[face][candidate]`: fetched, not yet consumed by the caller.
    slots: Vec<Vec<Option<Fetched>>>,
    /// First candidate of each face that has not been requested yet.
    cursor: Vec<usize>,
}

impl FaceSources {
    /// Resolves, filters and deduplicates every candidate of every face. No I/O.
    pub(crate) fn plan(
        faces: &[LocatedFontFace],
        no_network: bool,
        csp: Option<(&ContentSecurityPolicy, &Url)>,
    ) -> Self {
        let mut seen: HashSet<String> = HashSet::new();
        let planned: Vec<PlannedFace> = faces
            .iter()
            .map(|(base_url, face)| PlannedFace {
                family: face.family.clone(),
                sources: face_sources(face)
                    .into_iter()
                    .map(|source| plan_source(base_url, face, source, no_network, csp, &mut seen))
                    .collect(),
            })
            .collect();
        let slots = planned
            .iter()
            .map(|face| face.sources.iter().map(|_| None).collect())
            .collect();
        let cursor = vec![0; planned.len()];
        Self {
            planned,
            slots,
            cursor,
        }
    }

    /// Whether the face declared no supported `src` at all.
    pub(crate) fn is_empty(&self, face: usize) -> bool {
        self.planned[face].sources.is_empty()
    }

    /// Number of candidates declared by the face, including the ignored ones.
    pub(crate) fn candidates(&self, face: usize) -> usize {
        self.planned[face].sources.len()
    }

    /// How the caller must treat candidate `candidate` of `face`.
    pub(crate) fn candidate(&self, face: usize, candidate: usize) -> Candidate<'_> {
        match &self.planned[face].sources[candidate] {
            PlannedSource::Fetch(_) => Candidate::Fetch,
            PlannedSource::Skip(warning) => Candidate::Warning(warning),
            PlannedSource::Duplicate => Candidate::Duplicate,
        }
    }

    /// URL of a [`Candidate::Fetch`] source, for the warnings the caller builds itself.
    pub(crate) fn url(&self, face: usize, candidate: usize) -> &Url {
        match &self.planned[face].sources[candidate] {
            PlannedSource::Fetch(url) => url,
            PlannedSource::Skip(_) | PlannedSource::Duplicate => {
                unreachable!("url() is only defined for Candidate::Fetch")
            }
        }
    }

    /// Fetches candidate `candidate` of `face` and decodes it.
    ///
    /// The transfer piggybacks the first candidates of the faces ahead of `face`, so one
    /// wave covers `MAX_BATCH_CONCURRENCY` faces; results are stored per candidate and
    /// handed out in the order the caller asks for them.
    pub(crate) fn fetch(
        &mut self,
        face: usize,
        candidate: usize,
        loader: &mut ResourceLoader,
        caps: ByteCaps,
        allowance: Allowance,
    ) -> Fetched {
        self.cursor[face] = candidate + 1;
        if let Some(fetched) = self.slots[face][candidate].take() {
            return fetched;
        }
        // One request for this candidate, then the faces ahead: a wave never asks for
        // more than the attempts the caller still has, so a page that hits
        // `max_web_fonts` cannot make the prefetch read past the cap.
        let wave_limit = MAX_BATCH_CONCURRENCY.min(allowance.attempts_left.saturating_add(1));
        let mut wave = vec![(face, candidate)];
        for ahead in face + 1..self.planned.len() {
            if wave.len() >= wave_limit {
                break;
            }
            if let Some(pending) = self.pending_candidate(ahead) {
                wave.push((ahead, pending));
            }
        }
        let requests: Vec<(&Url, bool, bool)> = wave
            .iter()
            .map(|&(planned_face, planned_source)| {
                (self.url(planned_face, planned_source), true, true)
            })
            .collect();
        let results = loader.load_many_anonymous_cors(&requests);
        for (&(planned_face, planned_source), result) in wave.iter().zip(results) {
            let fetched = interpret(
                &self.planned[planned_face].family,
                self.url(planned_face, planned_source),
                result,
                caps,
                allowance.bytes_left,
            );
            self.slots[planned_face][planned_source] = Some(fetched);
        }
        self.slots[face][candidate]
            .take()
            .expect("the wave filled the requested candidate")
    }

    /// First not-yet-requested candidate of `face`, advancing past the ignored ones.
    fn pending_candidate(&mut self, face: usize) -> Option<usize> {
        let mut candidate = self.cursor[face];
        loop {
            match self.planned[face].sources.get(candidate) {
                None => return None,
                Some(PlannedSource::Fetch(_)) => break,
                Some(PlannedSource::Skip(_) | PlannedSource::Duplicate) => candidate += 1,
            }
        }
        self.cursor[face] = candidate;
        self.slots[face][candidate].is_none().then_some(candidate)
    }
}

/// Static filtering of one `src` entry: URL resolution, CSP, deduplication and
/// `--no-network` (order-independent, so it can run before any transfer).
fn plan_source(
    base_url: &Url,
    face: &megi_css::FontFaceRule,
    source: &str,
    no_network: bool,
    csp: Option<(&ContentSecurityPolicy, &Url)>,
    seen: &mut HashSet<String>,
) -> PlannedSource {
    let family = &face.family;
    let url = match base_url.join(source) {
        Ok(url) => url,
        Err(error) => {
            return PlannedSource::Skip(format!(
                "skipping @font-face \"{family}\" source {source}: {error}"
            ));
        }
    };
    if let Some((policy, document_url)) = csp
        && !policy.allows_font(&url, document_url)
    {
        return PlannedSource::Skip(format!(
            "skipping @font-face \"{family}\" source {url}: blocked by Content-Security-Policy"
        ));
    }
    // Two rules may point at the same file for different descriptors (a common
    // unicode-range / weight split), so the key keeps the descriptors (#665).
    let key = format!(
        "{}|{}|{}|{}|{:?}",
        url.cache_key(),
        face.family,
        face.weight,
        face.style,
        face.unicode_ranges
    );
    if !seen.insert(key) {
        return PlannedSource::Duplicate;
    }
    if no_network && matches!(url.scheme(), Scheme::Http | Scheme::Https) {
        return PlannedSource::Skip(format!(
            "skipping web font {url} for \"{family}\" (--no-network is set)"
        ));
    }
    PlannedSource::Fetch(url)
}

/// Turns one transfer into either the decoded face or the warning it must produce.
///
/// The order of the checks is the one the single-request loop had (#2244: an HTML 404
/// body never reaches the decoder; an over-budget candidate is not decoded at all).
fn interpret(
    family: &str,
    url: &Url,
    result: Result<Arc<Resource>, LoadError>,
    caps: ByteCaps,
    bytes_left: usize,
) -> Fetched {
    let resource = match result {
        Ok(resource) => resource,
        Err(error) => {
            return Fetched::Rejected(format!(
                "cannot load web font {url} for \"{family}\": {error}"
            ));
        }
    };
    if resource.status >= 400 {
        return Fetched::Rejected(format!(
            "web font {url} for \"{family}\" returned HTTP {}",
            resource.status
        ));
    }
    if resource.bytes.len() > caps.per_source {
        return Fetched::Rejected(format!(
            "web font {url} is too large ({} bytes > {})",
            resource.bytes.len(),
            caps.per_source
        ));
    }
    if resource.bytes.len() > bytes_left {
        return Fetched::Rejected(format!(
            "web font {url} exceeds the total budget ({} bytes)",
            caps.page_total
        ));
    }
    match megi_fonts::decode_web_font(&resource.bytes) {
        Ok(sfnt) => Fetched::Ready {
            encoded: resource.bytes.len(),
            sfnt,
        },
        Err(error) => Fetched::Rejected(format!(
            "cannot decode web font {url} for \"{family}\": {error}"
        )),
    }
}
