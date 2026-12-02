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

pub(crate) fn is_supported_format(format: &str) -> bool {
    base_format(format).is_some()
}

fn base_format_is_woff2(format: &str) -> bool {
    base_format(format) == Some("woff2")
}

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
    Fetch(Url),

    Skip(String),

    Duplicate,
}

struct PlannedFace {
    family: String,
    sources: Vec<PlannedSource>,
}

pub(crate) enum Fetched {
    Ready { encoded: usize, sfnt: Vec<u8> },

    Rejected(String),
}

pub(crate) enum Candidate<'a> {
    Fetch,

    Warning(&'a str),

    Duplicate,
}

#[derive(Clone, Copy)]
pub(crate) struct ByteCaps {
    pub per_source: usize,

    pub page_total: usize,
}

#[derive(Clone, Copy)]
pub(crate) struct Allowance {
    pub attempts_left: usize,

    pub bytes_left: usize,
}

pub(crate) struct FaceSources {
    planned: Vec<PlannedFace>,

    slots: Vec<Vec<Option<Fetched>>>,

    cursor: Vec<usize>,
}

impl FaceSources {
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

    pub(crate) fn is_empty(&self, face: usize) -> bool {
        self.planned[face].sources.is_empty()
    }

    pub(crate) fn candidates(&self, face: usize) -> usize {
        self.planned[face].sources.len()
    }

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
        let results = loader.load_many_checked(&requests);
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
