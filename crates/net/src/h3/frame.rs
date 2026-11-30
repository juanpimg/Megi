//! RFC 9114 HTTP/3 frames, stream types, settings, and RFC 7838 `Alt-Svc` parsing.
#![cfg_attr(not(feature = "tls"), allow(dead_code))]

use crate::error::FetchError;

use super::qpack::{decode_header_block, encode_header_block};
use super::varint::{decode_varint, encode_varint};

pub(crate) const STREAM_TYPE_CONTROL: u64 = 0x00;
pub(crate) const SETTINGS_QPACK_MAX_TABLE_CAPACITY: u64 = 0x01;
pub(crate) const SETTINGS_MAX_FIELD_SECTION_SIZE: u64 = 0x06;
pub(crate) const SETTINGS_QPACK_BLOCKED_STREAMS: u64 = 0x07;

const FRAME_DATA: u64 = 0x00;
const FRAME_HEADERS: u64 = 0x01;
const FRAME_CANCEL_PUSH: u64 = 0x03;
const FRAME_SETTINGS: u64 = 0x04;
const FRAME_GOAWAY: u64 = 0x07;
const FRAME_MAX_PUSH_ID: u64 = 0x0d;

/// Parsed HTTP/3 frame (RFC 9114 §7.2).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum H3Frame {
    Data(Vec<u8>),
    Headers(Vec<u8>),
    Settings(Vec<(u64, u64)>),
    Goaway(u64),
    CancelPush(u64),
    MaxPushId(u64),
    Unknown { frame_type: u64, payload: Vec<u8> },
}

/// Parsed HTTP/3 target advertised in an `Alt-Svc` response header (RFC 7838).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct H3AltSvc {
    pub host: Option<String>,
    pub port: u16,
    pub max_age_secs: Option<u64>,
}

/// Parses an `Alt-Svc` header value and returns the first valid `h3` service endpoint.
pub fn parse_alt_svc_h3(header_value: &str) -> Option<H3AltSvc> {
    if header_value.trim().eq_ignore_ascii_case("clear") {
        return None;
    }
    for entry in header_value.split(',') {
        let mut parts = entry.split(';').map(str::trim);
        let head = parts.next()?;
        let (proto, raw_authority) = head.split_once('=')?;
        if !proto.trim().eq_ignore_ascii_case("h3") {
            continue;
        }
        let auth = raw_authority.trim().trim_matches('"');
        let (host_part, port_str) = auth.rsplit_once(':')?;
        let port: u16 = port_str.parse().ok()?;
        let host = if host_part.is_empty() {
            None
        } else {
            Some(host_part.trim_matches(['[', ']']).to_owned())
        };
        let mut max_age_secs = None;
        for param in parts {
            if let Some((k, v)) = param.split_once('=')
                && k.trim().eq_ignore_ascii_case("ma")
            {
                max_age_secs = v.trim().parse::<u64>().ok();
            }
        }
        return Some(H3AltSvc {
            host,
            port,
            max_age_secs,
        });
    }
    None
}

pub(crate) fn encode_frame(frame: &H3Frame, out: &mut Vec<u8>) -> Result<(), FetchError> {
    match frame {
        H3Frame::Data(payload) => {
            encode_varint(FRAME_DATA, out)?;
            encode_varint(payload.len() as u64, out)?;
            out.extend_from_slice(payload);
        }
        H3Frame::Headers(payload) => {
            encode_varint(FRAME_HEADERS, out)?;
            encode_varint(payload.len() as u64, out)?;
            out.extend_from_slice(payload);
        }
        H3Frame::Settings(pairs) => {
            let mut body = Vec::new();
            for &(id, val) in pairs {
                encode_varint(id, &mut body)?;
                encode_varint(val, &mut body)?;
            }
            encode_varint(FRAME_SETTINGS, out)?;
            encode_varint(body.len() as u64, out)?;
            out.extend_from_slice(&body);
        }
        H3Frame::Goaway(id) => {
            let mut body = Vec::new();
            encode_varint(*id, &mut body)?;
            encode_varint(FRAME_GOAWAY, out)?;
            encode_varint(body.len() as u64, out)?;
            out.extend_from_slice(&body);
        }
        H3Frame::CancelPush(id) => {
            let mut body = Vec::new();
            encode_varint(*id, &mut body)?;
            encode_varint(FRAME_CANCEL_PUSH, out)?;
            encode_varint(body.len() as u64, out)?;
            out.extend_from_slice(&body);
        }
        H3Frame::MaxPushId(id) => {
            let mut body = Vec::new();
            encode_varint(*id, &mut body)?;
            encode_varint(FRAME_MAX_PUSH_ID, out)?;
            encode_varint(body.len() as u64, out)?;
            out.extend_from_slice(&body);
        }
        H3Frame::Unknown {
            frame_type,
            payload,
        } => {
            encode_varint(*frame_type, out)?;
            encode_varint(payload.len() as u64, out)?;
            out.extend_from_slice(payload);
        }
    }
    Ok(())
}

pub(crate) fn decode_frame(
    input: &[u8],
    max_payload: usize,
) -> Result<(H3Frame, usize), FetchError> {
    let (frame_type, c1) = decode_varint(input)?;
    let (len_u64, c2) = decode_varint(&input[c1..])?;
    let len = usize::try_from(len_u64)
        .map_err(|_| FetchError::Http3("H3 frame length overflow".into()))?;
    if len > max_payload {
        return Err(FetchError::ResponseTooLarge);
    }
    let start = c1 + c2;
    let end = start
        .checked_add(len)
        .ok_or_else(|| FetchError::Http3("H3 frame end overflow".into()))?;
    let Some(payload) = input.get(start..end) else {
        return Err(FetchError::Http3("truncated H3 frame payload".into()));
    };
    let frame = match frame_type {
        FRAME_DATA => H3Frame::Data(payload.to_vec()),
        FRAME_HEADERS => H3Frame::Headers(payload.to_vec()),
        FRAME_SETTINGS => {
            let mut pos = 0usize;
            let mut pairs = Vec::new();
            while pos < payload.len() {
                let (id, ci) = decode_varint(&payload[pos..])?;
                let (val, cv) = decode_varint(&payload[pos + ci..])?;
                pos += ci + cv;
                pairs.push((id, val));
            }
            H3Frame::Settings(pairs)
        }
        FRAME_GOAWAY => {
            let (id, _) = decode_varint(payload)?;
            H3Frame::Goaway(id)
        }
        FRAME_CANCEL_PUSH => {
            let (id, _) = decode_varint(payload)?;
            H3Frame::CancelPush(id)
        }
        FRAME_MAX_PUSH_ID => {
            let (id, _) = decode_varint(payload)?;
            H3Frame::MaxPushId(id)
        }
        _ => H3Frame::Unknown {
            frame_type,
            payload: payload.to_vec(),
        },
    };
    Ok((frame, end))
}

/// Encodes an HTTP/3 control stream header (`STREAM_TYPE_CONTROL` + initial `SETTINGS`).
pub(crate) fn encode_control_stream(max_header_bytes: usize) -> Result<Vec<u8>, FetchError> {
    let mut out = Vec::new();
    encode_varint(STREAM_TYPE_CONTROL, &mut out)?;
    encode_frame(
        &H3Frame::Settings(vec![
            (SETTINGS_QPACK_MAX_TABLE_CAPACITY, 0),
            (SETTINGS_MAX_FIELD_SECTION_SIZE, max_header_bytes as u64),
            (SETTINGS_QPACK_BLOCKED_STREAMS, 0),
        ]),
        &mut out,
    )?;
    Ok(out)
}

/// Encodes one HTTP/3 request stream (`HEADERS` + optional `DATA`).
pub(crate) fn encode_request_stream(
    method: &str,
    scheme: &str,
    authority: &str,
    path: &str,
    extra_headers: &[(String, String)],
    body: &[u8],
) -> Result<Vec<u8>, FetchError> {
    let mut all_headers = Vec::with_capacity(4 + extra_headers.len());
    all_headers.push((":method".to_owned(), method.to_owned()));
    all_headers.push((":scheme".to_owned(), scheme.to_owned()));
    all_headers.push((":authority".to_owned(), authority.to_owned()));
    all_headers.push((":path".to_owned(), path.to_owned()));
    for (name, value) in extra_headers {
        let lower = name.to_ascii_lowercase();
        if matches!(
            lower.as_str(),
            "connection" | "keep-alive" | "proxy-connection" | "transfer-encoding" | "upgrade"
        ) || lower.starts_with(':')
        {
            continue;
        }
        all_headers.push((lower, value.clone()));
    }
    let block = encode_header_block(&all_headers)?;
    let mut out = Vec::new();
    encode_frame(&H3Frame::Headers(block), &mut out)?;
    if !body.is_empty() {
        encode_frame(&H3Frame::Data(body.to_vec()), &mut out)?;
    }
    Ok(out)
}

/// Decoded HTTP/3 response triple `(status, headers, body)`.
pub(crate) type DecodedH3Parts = (u16, Vec<(String, String)>, Vec<u8>);

/// Decodes one HTTP/3 response stream into `(status, headers, body)`.
pub(crate) fn decode_response_stream(
    bytes: &[u8],
    max_header_bytes: usize,
    max_body_bytes: usize,
) -> Result<DecodedH3Parts, FetchError> {
    let max_frame = max_header_bytes.max(max_body_bytes).saturating_add(4096);
    let mut pos = 0usize;
    let mut status: Option<u16> = None;
    let mut headers = Vec::new();
    let mut body = Vec::new();

    while pos < bytes.len() {
        let (frame, consumed) = decode_frame(&bytes[pos..], max_frame)?;
        pos += consumed;
        match frame {
            H3Frame::Headers(block) => {
                let decoded = decode_header_block(&block, max_header_bytes)?;
                if status.is_none() {
                    for (k, v) in decoded {
                        if k == ":status" {
                            status = v.parse::<u16>().ok();
                        } else if !k.starts_with(':') {
                            headers.push((k, v));
                        }
                    }
                }
            }
            H3Frame::Data(chunk) => {
                if body.len().saturating_add(chunk.len()) > max_body_bytes {
                    return Err(FetchError::ResponseTooLarge);
                }
                body.extend_from_slice(&chunk);
            }
            _ => {}
        }
    }

    let status = status
        .ok_or_else(|| FetchError::InvalidResponse("HTTP/3 response missing :status".into()))?;
    Ok((status, headers, body))
}
