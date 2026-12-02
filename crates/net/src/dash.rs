//! MPEG-DASH MPD manifest subset parser and ABR representation selector (YouTube plan Task 7).
//!
//! Pure safe Rust zero-dependency parser supporting `<MPD>`, `<AdaptationSet>`,
//! `<Representation>`, `<BaseURL>`, `<SegmentList>`/`<SegmentURL>`, and
//! `<SegmentBase>`/`<Initialization range="...">`.

use std::fmt;

/// Typed error returned by [`DashManifest::parse`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DashError {
    /// Input XML was empty or whitespace-only.
    EmptyInput,
    /// Input did not contain a valid `<MPD>` root or any `<Representation>`.
    InvalidManifest(&'static str),
}

impl fmt::Display for DashError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::EmptyInput => write!(f, "empty DASH MPD manifest"),
            Self::InvalidManifest(reason) => write!(f, "invalid DASH MPD manifest: {reason}"),
        }
    }
}

impl std::error::Error for DashError {}

/// Inclusive HTTP byte range (`start-end`) from `<Initialization range>` or `indexRange`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ByteSpan {
    pub start: u64,
    pub end: u64,
}

/// One segment fetch instruction (resolved URL plus optional HTTP Range span).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SegmentRequest {
    pub url: String,
    pub range: Option<ByteSpan>,
}

/// One encoded stream variant inside an `<AdaptationSet>`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Representation {
    pub id: String,
    pub bandwidth: u64,
    pub width: u32,
    pub height: u32,
    pub codecs: String,
    pub mime_type: String,
    pub base_url: Option<String>,
    pub init: Option<SegmentRequest>,
    pub segments: Vec<SegmentRequest>,
    pub segment_duration_secs: f64,
}

/// Parsed DASH MPD manifest containing media representations.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct DashManifest {
    representations: Vec<Representation>,
}

impl DashManifest {
    /// Parses a subset of MPEG-DASH MPD XML into representations and segment lists.
    pub fn parse(xml: &str) -> Result<Self, DashError> {
        let trimmed = xml.trim();
        if trimmed.is_empty() {
            return Err(DashError::EmptyInput);
        }
        if !trimmed.contains("<MPD") {
            return Err(DashError::InvalidManifest("missing <MPD> root element"));
        }

        let mut representations = Vec::new();
        let mut adapt_mime = String::new();
        let mut adapt_codecs = String::new();
        let mut mpd_base = String::new();
        let mut current: Option<Representation> = None;
        let mut timescale = 1000u32;
        let mut seg_dur = 0u64;

        let mut cursor = trimmed;
        while let Some(lt) = cursor.find('<') {
            cursor = &cursor[lt + 1..];
            let Some(gt) = cursor.find('>') else {
                break;
            };
            let raw_tag = cursor[..gt].trim();
            cursor = &cursor[gt + 1..];

            if raw_tag.starts_with('?') || raw_tag.starts_with('!') {
                continue;
            }
            if let Some(stripped) = raw_tag.strip_prefix('/') {
                let end_name = stripped.trim();
                if end_name == "Representation"
                    && let Some(rep) = current.take()
                {
                    representations.push(finalize_rep(rep, timescale, seg_dur));
                } else if end_name == "AdaptationSet" {
                    adapt_mime.clear();
                    adapt_codecs.clear();
                }
                continue;
            }

            let self_closing = raw_tag.ends_with('/');
            let inner = raw_tag.trim_end_matches('/').trim();
            let (name, attrs_str) = split_tag_name(inner);
            match name {
                "AdaptationSet" => {
                    adapt_mime = attr(attrs_str, "mimeType").unwrap_or_default();
                    adapt_codecs = attr(attrs_str, "codecs").unwrap_or_default();
                }
                "Representation" => {
                    timescale = 1000;
                    seg_dur = 0;
                    let rep = Representation {
                        id: attr(attrs_str, "id").unwrap_or_default(),
                        bandwidth: attr_u64(attrs_str, "bandwidth").unwrap_or(0),
                        width: attr_u64(attrs_str, "width").unwrap_or(0) as u32,
                        height: attr_u64(attrs_str, "height").unwrap_or(0) as u32,
                        codecs: attr(attrs_str, "codecs").unwrap_or_else(|| adapt_codecs.clone()),
                        mime_type: attr(attrs_str, "mimeType")
                            .unwrap_or_else(|| adapt_mime.clone()),
                        base_url: (!mpd_base.is_empty()).then(|| mpd_base.clone()),
                        ..Representation::default()
                    };
                    if self_closing {
                        representations.push(finalize_rep(rep, timescale, seg_dur));
                    } else {
                        current = Some(rep);
                    }
                }
                "BaseURL" if !self_closing => {
                    if let Some(end) = cursor.find("</BaseURL>") {
                        let text = cursor[..end].trim().to_owned();
                        cursor = &cursor[end + "</BaseURL>".len()..];
                        if let Some(rep) = &mut current {
                            rep.base_url = Some(text);
                        } else {
                            mpd_base = text;
                        }
                    }
                }
                "SegmentList" => {
                    timescale = attr_u64(attrs_str, "timescale").unwrap_or(1000).max(1) as u32;
                    seg_dur = attr_u64(attrs_str, "duration").unwrap_or(0);
                }
                "SegmentBase" => {
                    if let Some(span) = attr(attrs_str, "indexRange").and_then(|s| parse_range(&s))
                        && let Some(rep) = &mut current
                    {
                        rep.segments.push(SegmentRequest {
                            url: rep.base_url.clone().unwrap_or_default(),
                            range: Some(span),
                        });
                    }
                }
                "Initialization" => {
                    if let Some(rep) = &mut current {
                        let src = attr(attrs_str, "sourceURL").unwrap_or_default();
                        let range = attr(attrs_str, "range").and_then(|s| parse_range(&s));
                        rep.init = Some(SegmentRequest { url: src, range });
                    }
                }
                "SegmentURL" => {
                    if let Some(rep) = &mut current {
                        let media = attr(attrs_str, "media").unwrap_or_default();
                        let range = attr(attrs_str, "mediaRange").and_then(|s| parse_range(&s));
                        rep.segments.push(SegmentRequest { url: media, range });
                    }
                }
                _ => {}
            }
        }
        if let Some(rep) = current.take() {
            representations.push(finalize_rep(rep, timescale, seg_dur));
        }
        if representations.is_empty() {
            return Err(DashError::InvalidManifest("no <Representation> found"));
        }
        Ok(Self { representations })
    }

    /// All parsed representations in manifest order.
    #[must_use]
    pub fn representations(&self) -> &[Representation] {
        &self.representations
    }

    /// Chooses the highest-bandwidth representation fitting within `(bandwidth_bps, max_width, max_height)`,
    /// falling back to the lowest-bandwidth stream if every variant exceeds those caps.
    #[must_use]
    pub fn select_for(
        &self,
        bandwidth_bps: u64,
        max_width: u32,
        max_height: u32,
    ) -> Option<&Representation> {
        let fitting = self
            .representations
            .iter()
            .filter(|r| {
                r.bandwidth <= bandwidth_bps
                    && (r.width == 0 || r.width <= max_width)
                    && (r.height == 0 || r.height <= max_height)
            })
            .max_by_key(|r| r.bandwidth);
        fitting.or_else(|| self.representations.iter().min_by_key(|r| r.bandwidth))
    }

    /// Resolves init + media [`SegmentRequest`] items intersecting `time_range` (if given).
    #[must_use]
    pub fn segment_requests(
        &self,
        rep: &Representation,
        time_range: Option<(f64, f64)>,
    ) -> Vec<SegmentRequest> {
        let mut out = Vec::new();
        if let Some(init) = &rep.init {
            out.push(resolve_req(rep.base_url.as_deref(), init));
        }
        let seg_dur = rep.segment_duration_secs;
        for (idx, seg) in rep.segments.iter().enumerate() {
            if let Some((start, end)) = time_range
                && seg_dur > 0.0
            {
                let seg_start = idx as f64 * seg_dur;
                let seg_end = seg_start + seg_dur;
                if seg_end <= start || seg_start >= end {
                    continue;
                }
            }
            out.push(resolve_req(rep.base_url.as_deref(), seg));
        }
        out
    }

    /// Convenience wrapper returning resolved URL strings for `rep` and `time_range`.
    #[must_use]
    pub fn segment_urls(
        &self,
        rep: &Representation,
        time_range: Option<(f64, f64)>,
    ) -> Vec<String> {
        self.segment_requests(rep, time_range)
            .into_iter()
            .map(|r| r.url)
            .collect()
    }
}

fn finalize_rep(mut rep: Representation, timescale: u32, seg_dur: u64) -> Representation {
    if seg_dur > 0 && timescale > 0 {
        rep.segment_duration_secs = seg_dur as f64 / f64::from(timescale);
    }
    rep
}

fn resolve_req(base: Option<&str>, req: &SegmentRequest) -> SegmentRequest {
    let url = if req.url.is_empty() {
        base.unwrap_or("").to_owned()
    } else if req.url.starts_with("http://")
        || req.url.starts_with("https://")
        || req.url.starts_with("file://")
    {
        req.url.clone()
    } else if let Some(base_url) = base {
        format!("{base_url}{}", req.url)
    } else {
        req.url.clone()
    };
    SegmentRequest {
        url,
        range: req.range,
    }
}

fn split_tag_name(s: &str) -> (&str, &str) {
    match s.find(char::is_whitespace) {
        Some(idx) => (&s[..idx], s[idx..].trim_start()),
        None => (s, ""),
    }
}

fn attr(attrs: &str, name: &str) -> Option<String> {
    let pattern = format!("{name}=");
    let mut scan = attrs;
    while let Some(pos) = scan.find(&pattern) {
        let before_ok = pos == 0 || scan.as_bytes()[pos - 1].is_ascii_whitespace();
        let after = &scan[pos + pattern.len()..];
        if before_ok && let Some(quote) = after.chars().next().filter(|c| *c == '"' || *c == '\'') {
            let rest = &after[1..];
            if let Some(end) = rest.find(quote) {
                return Some(rest[..end].to_owned());
            }
        }
        scan = &scan[pos + pattern.len()..];
    }
    None
}

fn attr_u64(attrs: &str, name: &str) -> Option<u64> {
    attr(attrs, name)?.trim().parse::<u64>().ok()
}

fn parse_range(raw: &str) -> Option<ByteSpan> {
    let (s, e) = raw.split_once('-')?;
    let start = s.trim().parse::<u64>().ok()?;
    let end = e.trim().parse::<u64>().ok()?;
    (end >= start).then_some(ByteSpan { start, end })
}
