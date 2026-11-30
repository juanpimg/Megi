//! Minimal RFC 9204 QPACK header codec (`SETTINGS_QPACK_MAX_TABLE_CAPACITY = 0`).
//!
//! Supports all 99 static-table entries from RFC 9204 Appendix A, prefixed integers,
//! Huffman decoding (reusing `crate::h2::hpack::huffman_decode`), and static/literal
//! field line encoding and decoding with header-size caps.

use crate::error::FetchError;
use crate::h2::hpack::huffman_decode;

/// RFC 9204 Appendix A static table (`index 0..=98`).
const STATIC_TABLE: [(&str, &str); 99] = [
    (":authority", ""),
    (":path", "/"),
    ("age", "0"),
    ("content-disposition", ""),
    ("content-length", "0"),
    ("cookie", ""),
    ("date", ""),
    ("etag", ""),
    ("if-modified-since", ""),
    ("if-none-match", ""),
    ("last-modified", ""),
    ("link", ""),
    ("location", ""),
    ("referer", ""),
    ("set-cookie", ""),
    (":method", "CONNECT"),
    (":method", "DELETE"),
    (":method", "GET"),
    (":method", "HEAD"),
    (":method", "OPTIONS"),
    (":method", "POST"),
    (":method", "PUT"),
    (":scheme", "http"),
    (":scheme", "https"),
    (":status", "103"),
    (":status", "200"),
    (":status", "304"),
    (":status", "404"),
    (":status", "503"),
    ("accept", "*/*"),
    ("accept", "application/dns-message"),
    ("accept-encoding", "gzip, deflate, br"),
    ("accept-ranges", "bytes"),
    ("access-control-allow-headers", "cache-control"),
    ("access-control-allow-headers", "content-type"),
    ("access-control-allow-origin", "*"),
    ("cache-control", "max-age=0"),
    ("cache-control", "max-age=2592000"),
    ("cache-control", "max-age=604800"),
    ("cache-control", "no-cache"),
    ("cache-control", "no-store"),
    ("cache-control", "public, max-age=31536000"),
    ("content-encoding", "br"),
    ("content-encoding", "gzip"),
    ("content-type", "application/dns-message"),
    ("content-type", "application/javascript"),
    ("content-type", "application/json"),
    ("content-type", "application/x-www-form-urlencoded"),
    ("content-type", "image/gif"),
    ("content-type", "image/jpeg"),
    ("content-type", "image/png"),
    ("content-type", "text/css"),
    ("content-type", "text/html; charset=utf-8"),
    ("content-type", "text/plain"),
    ("content-type", "text/plain;charset=utf-8"),
    ("range", "bytes=0-"),
    ("strict-transport-security", "max-age=31536000"),
    (
        "strict-transport-security",
        "max-age=31536000; includesubdomains",
    ),
    (
        "strict-transport-security",
        "max-age=31536000; includesubdomains; preload",
    ),
    ("vary", "accept-encoding"),
    ("vary", "origin"),
    ("x-content-type-options", "nosniff"),
    ("x-xss-protection", "1; mode=block"),
    (":status", "100"),
    (":status", "204"),
    (":status", "206"),
    (":status", "302"),
    (":status", "400"),
    (":status", "403"),
    (":status", "421"),
    (":status", "425"),
    (":status", "500"),
    ("accept-language", ""),
    ("access-control-allow-credentials", "FALSE"),
    ("access-control-allow-credentials", "TRUE"),
    ("access-control-allow-headers", "*"),
    ("access-control-allow-methods", "get"),
    ("access-control-allow-methods", "get, post, options"),
    ("access-control-allow-methods", "options"),
    ("access-control-expose-headers", "content-length"),
    ("access-control-request-headers", "content-type"),
    ("access-control-request-method", "get"),
    ("access-control-request-method", "post"),
    ("alt-svc", "clear"),
    ("authorization", ""),
    (
        "content-security-policy",
        "script-src 'none'; object-src 'none'; base-uri 'none'",
    ),
    ("early-data", "1"),
    ("expect-ct", ""),
    ("forwarded", ""),
    ("if-range", ""),
    ("origin", ""),
    ("purpose", "prefetch"),
    ("server", ""),
    ("timing-allow-origin", "*"),
    ("upgrade-insecure-requests", "1"),
    ("user-agent", ""),
    ("x-forwarded-for", ""),
    ("x-frame-options", "deny"),
    ("x-frame-options", "sameorigin"),
];

fn encode_prefixed_int(mut value: u64, prefix_bits: u8, first_mask: u8, out: &mut Vec<u8>) {
    let max_prefix = (1u64 << prefix_bits) - 1;
    if value < max_prefix {
        out.push(first_mask | (value as u8));
        return;
    }
    out.push(first_mask | (max_prefix as u8));
    value -= max_prefix;
    while value >= 128 {
        out.push(((value as u8) & 0x7f) | 0x80);
        value >>= 7;
    }
    out.push(value as u8);
}

fn decode_prefixed_int(input: &[u8], prefix_bits: u8) -> Result<(u64, usize), FetchError> {
    let Some(&first) = input.first() else {
        return Err(FetchError::Http3("truncated QPACK integer".into()));
    };
    let mask = ((1u16 << prefix_bits) - 1) as u8;
    let mut value = u64::from(first & mask);
    if value < u64::from(mask) {
        return Ok((value, 1));
    }
    let mut shift = 0u32;
    for (idx, &byte) in input[1..].iter().enumerate() {
        if shift >= 56 {
            return Err(FetchError::Http3("QPACK integer overflow".into()));
        }
        value = value
            .checked_add(u64::from(byte & 0x7f) << shift)
            .ok_or_else(|| FetchError::Http3("QPACK integer overflow".into()))?;
        if (byte & 0x80) == 0 {
            return Ok((value, idx + 2));
        }
        shift += 7;
    }
    Err(FetchError::Http3("unterminated QPACK integer".into()))
}

fn encode_literal_str(s: &[u8], prefix_bits: u8, huffman_bit: u8, mask: u8, out: &mut Vec<u8>) {
    let _ = huffman_bit; // raw UTF-8/ASCII literal encoding (H=0)
    encode_prefixed_int(s.len() as u64, prefix_bits, mask, out);
    out.extend_from_slice(s);
}

fn decode_qpack_str(input: &[u8], prefix_bits: u8) -> Result<(String, usize), FetchError> {
    let Some(&first) = input.first() else {
        return Err(FetchError::Http3("truncated QPACK string".into()));
    };
    let huffman = (first & (1u8 << prefix_bits)) != 0;
    let (len, int_len) = decode_prefixed_int(input, prefix_bits)?;
    let len_usize = usize::try_from(len)
        .map_err(|_| FetchError::Http3("QPACK string length overflow".into()))?;
    let end = int_len
        .checked_add(len_usize)
        .ok_or_else(|| FetchError::Http3("QPACK string offset overflow".into()))?;
    let Some(raw) = input.get(int_len..end) else {
        return Err(FetchError::Http3("truncated QPACK string payload".into()));
    };
    let decoded_bytes = if huffman {
        huffman_decode(raw).map_err(|err| FetchError::Http3(err.to_string()))?
    } else {
        raw.to_vec()
    };
    let text = String::from_utf8(decoded_bytes)
        .map_err(|_| FetchError::Http3("non-UTF-8 QPACK header string".into()))?;
    Ok((text, end))
}

/// Encodes `(name, value)` header pairs into an RFC 9204 QPACK header block (`RIC = 0`).
pub fn encode_header_block(headers: &[(String, String)]) -> Result<Vec<u8>, FetchError> {
    // Prefix: Required Insert Count = 0, Delta Base = 0.
    let mut out = vec![0x00, 0x00];
    for (name, value) in headers {
        let lower = name.to_ascii_lowercase();
        if let Some((idx, _)) = STATIC_TABLE
            .iter()
            .enumerate()
            .find(|&(_, &(sn, sv))| sn == lower && sv == value)
        {
            // Indexed Field Line (Static T=1): 1 | 1 | Index(6+)
            encode_prefixed_int(idx as u64, 6, 0b1100_0000, &mut out);
        } else if let Some((idx, _)) = STATIC_TABLE
            .iter()
            .enumerate()
            .find(|&(_, &(sn, _))| sn == lower)
        {
            // Literal Field Line with Name Reference (Static T=1): 01 | N=0 | T=1 | Index(4+)
            encode_prefixed_int(idx as u64, 4, 0b0101_0000, &mut out);
            encode_literal_str(value.as_bytes(), 7, 0x80, 0x00, &mut out);
        } else {
            // Literal Field Line with Literal Name: 001 | N=0 | H=0 | NameLen(3+)
            encode_literal_str(lower.as_bytes(), 3, 0x08, 0b0010_0000, &mut out);
            encode_literal_str(value.as_bytes(), 7, 0x80, 0x00, &mut out);
        }
    }
    Ok(out)
}

/// Decodes an RFC 9204 QPACK header block (`RIC = 0`), enforcing `max_header_bytes`.
pub fn decode_header_block(
    block: &[u8],
    max_header_bytes: usize,
) -> Result<Vec<(String, String)>, FetchError> {
    let (ric, c1) = decode_prefixed_int(block, 8)?;
    if ric != 0 {
        return Err(FetchError::Http3(
            "non-zero QPACK Required Insert Count unsupported with table capacity 0".into(),
        ));
    }
    let rest = &block[c1..];
    let (_delta_base, c2) = decode_prefixed_int(rest, 7)?;
    let mut pos = c1 + c2;
    let mut out = Vec::new();
    let mut accounted = 0usize;

    while pos < block.len() {
        let first = block[pos];
        let (name, value, consumed) = if (first & 0x80) != 0 {
            if (first & 0x40) == 0 {
                return Err(FetchError::Http3(
                    "QPACK dynamic table entry referenced with capacity 0".into(),
                ));
            }
            let (idx, c) = decode_prefixed_int(&block[pos..], 6)?;
            let &(n, v) = STATIC_TABLE
                .get(idx as usize)
                .ok_or_else(|| FetchError::Http3(format!("invalid QPACK static index {idx}")))?;
            (n.to_owned(), v.to_owned(), c)
        } else if (first & 0x40) != 0 {
            if (first & 0x10) == 0 {
                return Err(FetchError::Http3(
                    "QPACK dynamic name reference unsupported with capacity 0".into(),
                ));
            }
            let (idx, c_idx) = decode_prefixed_int(&block[pos..], 4)?;
            let &(n, _) = STATIC_TABLE
                .get(idx as usize)
                .ok_or_else(|| FetchError::Http3(format!("invalid QPACK static index {idx}")))?;
            let (val, c_val) = decode_qpack_str(&block[pos + c_idx..], 7)?;
            (n.to_owned(), val, c_idx + c_val)
        } else if (first & 0x20) != 0 {
            let (name, c_name) = decode_qpack_str(&block[pos..], 3)?;
            let (val, c_val) = decode_qpack_str(&block[pos + c_name..], 7)?;
            (name.to_ascii_lowercase(), val, c_name + c_val)
        } else {
            return Err(FetchError::Http3(format!(
                "unsupported QPACK field line prefix 0x{first:02x}"
            )));
        };

        pos += consumed;
        accounted = accounted.saturating_add(name.len() + value.len() + 32);
        if accounted > max_header_bytes {
            return Err(FetchError::HeadersTooLarge);
        }
        out.push((name, value));
    }
    Ok(out)
}
