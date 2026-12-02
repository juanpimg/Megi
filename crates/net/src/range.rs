//! HTTP byte ranges (`Range`/`Content-Range`/`Accept-Ranges`) for resource fetches.
//!
//! Implements the single-range subset of RFC 9110 §14:
//!
//! - [`ByteRange::parse`] accepts `bytes=start-end`, `bytes=start-` and the suffix form
//!   `bytes=-length`; multi-range requests (`bytes=0-1,4-5`) are rejected
//!   ([`RangeError::MultiRange`]) because the response would need
//!   `multipart/byteranges` (documented limitation).
//! - [`ByteRange::resolve`] turns a range into an inclusive `(start, end)` pair for a known
//!   content length, returning `None` for unsatisfiable ranges (the caller can answer
//!   `416`; this client surfaces the server's status verbatim).
//! - [`ContentRange::parse`] parses `Content-Range: bytes 0-499/1234` and the unsatisfied
//!   form `bytes */1234`.
//!
//! [`crate::FetchOptions::range`] makes the HTTP client send the `Range` header;
//! [`crate::Response::content_range`]/[`crate::Response::accept_ranges`] expose the
//! response metadata. The loader has [`crate::ResourceLoader::load_range`] for a one-shot
//! partial fetch (not cached; no `If-Range`, resume or streaming — documented).

use std::fmt;

/// A single HTTP byte range request.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ByteRange {
    FromTo { start: u64, end: u64 },

    From { start: u64 },

    Suffix { length: u64 },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RangeError {
    UnsupportedUnit(String),

    Empty,

    Invalid(String),

    MultiRange,
}

impl fmt::Display for RangeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnsupportedUnit(value) => {
                write!(f, "unsupported range unit (expected bytes=): `{value}`")
            }
            Self::Empty => f.write_str("empty byte range"),
            Self::Invalid(value) => write!(f, "invalid byte range `{value}`"),
            Self::MultiRange => f.write_str("multiple byte ranges are not supported"),
        }
    }
}

impl std::error::Error for RangeError {}

impl ByteRange {
    pub fn parse(header: &str) -> Result<Self, RangeError> {
        let header = header.trim();
        let lower = header.to_ascii_lowercase();
        let Some(rest) = lower.strip_prefix("bytes=") else {
            return Err(RangeError::UnsupportedUnit(header.to_owned()));
        };

        let rest = &header[header.len() - rest.len()..];
        let rest = rest.trim();
        if rest.is_empty() {
            return Err(RangeError::Empty);
        }
        if rest.contains(',') {
            return Err(RangeError::MultiRange);
        }
        let (raw_start, raw_end) = rest
            .split_once('-')
            .ok_or_else(|| RangeError::Invalid(rest.to_owned()))?;
        let raw_start = raw_start.trim();
        let raw_end = raw_end.trim();
        if raw_start.is_empty() {
            let length: u64 = raw_end
                .parse()
                .map_err(|_| RangeError::Invalid(rest.to_owned()))?;
            if length == 0 {
                return Err(RangeError::Invalid(rest.to_owned()));
            }
            return Ok(Self::Suffix { length });
        }
        let start: u64 = raw_start
            .parse()
            .map_err(|_| RangeError::Invalid(rest.to_owned()))?;
        if raw_end.is_empty() {
            return Ok(Self::From { start });
        }
        let end: u64 = raw_end
            .parse()
            .map_err(|_| RangeError::Invalid(rest.to_owned()))?;
        if end < start {
            return Err(RangeError::Invalid(rest.to_owned()));
        }
        Ok(Self::FromTo { start, end })
    }

    pub fn header_value(&self) -> String {
        match self {
            Self::FromTo { start, end } => format!("bytes={start}-{end}"),
            Self::From { start } => format!("bytes={start}-"),
            Self::Suffix { length } => format!("bytes=-{length}"),
        }
    }

    pub fn resolve(&self, content_length: u64) -> Option<(u64, u64)> {
        if content_length == 0 {
            return None;
        }
        let last = content_length - 1;
        match *self {
            Self::FromTo { start, end } => {
                if start > last {
                    None
                } else {
                    Some((start, end.min(last)))
                }
            }
            Self::From { start } => {
                if start > last {
                    None
                } else {
                    Some((start, last))
                }
            }
            Self::Suffix { length } => {
                if length == 0 {
                    None
                } else {
                    Some((content_length.saturating_sub(length), last))
                }
            }
        }
    }
}

impl fmt::Display for ByteRange {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.header_value())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ContentRange {
    pub start: u64,

    pub end: u64,

    pub total: Option<u64>,

    pub unsatisfied: bool,
}

impl ContentRange {
    pub fn parse(header: &str) -> Option<Self> {
        // Range units are case-insensitive (RFC 9110 §14.1): compare on a lowered copy and
        // keep the original slice for the numeric part (ASCII lowering preserves byte offsets).
        let header = header.trim();
        let lower = header.to_ascii_lowercase();
        let rest = lower.strip_prefix("bytes")?;
        let rest = header.get(header.len() - rest.len()..)?.trim();
        let (range_part, total_part) = rest.split_once('/')?;
        let total = total_part.trim();
        let total = if total == "*" {
            None
        } else {
            Some(total.parse::<u64>().ok()?)
        };
        let range_part = range_part.trim();
        if range_part == "*" {
            return Some(Self {
                start: 0,
                end: 0,
                total,
                unsatisfied: true,
            });
        }
        let (raw_start, raw_end) = range_part.split_once('-')?;
        let start: u64 = raw_start.trim().parse().ok()?;
        let end: u64 = raw_end.trim().parse().ok()?;
        if end < start || total.is_some_and(|total| end >= total) {
            return None;
        }
        Some(Self {
            start,
            end,
            total,
            unsatisfied: false,
        })
    }

    pub const fn length(&self) -> u64 {
        if self.unsatisfied {
            0
        } else {
            self.end.saturating_sub(self.start).saturating_add(1)
        }
    }
}

impl fmt::Display for ContentRange {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let total = self
            .total
            .map_or_else(|| "*".to_owned(), |total| total.to_string());
        if self.unsatisfied {
            write!(f, "bytes */{total}")
        } else {
            write!(f, "bytes {}-{}/{total}", self.start, self.end)
        }
    }
}
