//! QUIC variable-length integer encoding/decoding (RFC 9000 §16).
#![cfg_attr(not(feature = "tls"), allow(dead_code))]

use crate::error::FetchError;

/// Maximum value representable in a 62-bit QUIC variable-length integer.
pub const MAX_VARINT: u64 = (1u64 << 62) - 1;

/// Encoded byte length of `value` (`1`, `2`, `4`, or `8`), or `None` if `> MAX_VARINT`.
pub const fn varint_len(value: u64) -> Option<usize> {
    if value <= 63 {
        Some(1)
    } else if value <= 16_383 {
        Some(2)
    } else if value <= 1_073_741_823 {
        Some(4)
    } else if value <= MAX_VARINT {
        Some(8)
    } else {
        None
    }
}

/// Appends `value` as a QUIC variable-length integer to `out`.
pub fn encode_varint(value: u64, out: &mut Vec<u8>) -> Result<(), FetchError> {
    if value <= 63 {
        out.push(value as u8);
    } else if value <= 16_383 {
        let v = (value as u16) | 0x4000;
        out.extend_from_slice(&v.to_be_bytes());
    } else if value <= 1_073_741_823 {
        let v = (value as u32) | 0x8000_0000;
        out.extend_from_slice(&v.to_be_bytes());
    } else if value <= MAX_VARINT {
        let v = value | 0xC000_0000_0000_0000;
        out.extend_from_slice(&v.to_be_bytes());
    } else {
        return Err(FetchError::Http3(format!(
            "varint value {value} exceeds 2^62 - 1"
        )));
    }
    Ok(())
}

/// Appends `value` encoded unconditionally as a 2-byte QUIC varint (`<= 16_383`).
pub(crate) fn encode_varint_u14(value: u16, out: &mut Vec<u8>) -> Result<(), FetchError> {
    if value > 16_383 {
        return Err(FetchError::Http3(format!(
            "2-byte varint overflow: {value}"
        )));
    }
    out.extend_from_slice(&(value | 0x4000).to_be_bytes());
    Ok(())
}

/// Decodes one QUIC variable-length integer from `input`, returning `(value, bytes_consumed)`.
pub fn decode_varint(input: &[u8]) -> Result<(u64, usize), FetchError> {
    let Some(&first) = input.first() else {
        return Err(FetchError::Http3("unexpected EOF decoding varint".into()));
    };
    let len = 1usize << (first >> 6);
    if input.len() < len {
        return Err(FetchError::Http3(
            "truncated QUIC variable-length integer".into(),
        ));
    }
    let val = match len {
        1 => u64::from(first & 0x3f),
        2 => u64::from(u16::from_be_bytes([first & 0x3f, input[1]])),
        4 => u64::from(u32::from_be_bytes([
            first & 0x3f,
            input[1],
            input[2],
            input[3],
        ])),
        8 => u64::from_be_bytes([
            first & 0x3f,
            input[1],
            input[2],
            input[3],
            input[4],
            input[5],
            input[6],
            input[7],
        ]),
        _ => unreachable!(),
    };
    Ok((val, len))
}
