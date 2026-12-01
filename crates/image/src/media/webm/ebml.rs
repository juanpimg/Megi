//! EBML primitive readers shared by the WebM demuxer and the block/lacing parser.
//!
//! RFC 8794 §4.1 defines the VINT *width* from the leading-zero count of the first octet, and
//! §4.2/§4.3 define the remaining `VINT_DATA` bits, which are **unsigned**. Matroska reuses the
//! same octet layout for *signed* lace size deltas (RFC 9559 §10.3.3) by mapping the unsigned
//! value with `value - (2^((7 * n) - 1) - 1)`; that bias is the only signed VINT in the
//! container and it is implemented here, not on the block track number (RFC 9559 §10.1).

use crate::media::MediaError;

/// Reads an EBML element ID (RFC 8794 §4.3): the full four-bit-class prefix is kept, so
/// `1A45DFA3` and `A3` stay distinct.
pub(super) fn read_vint_id(input: &[u8]) -> Result<(u32, usize), MediaError> {
    let &first = input.first().ok_or(MediaError::Truncated("EBML ID"))?;
    let len = first.leading_zeros() as usize + 1;
    if !(1..=4).contains(&len) || input.len() < len {
        return Err(MediaError::InvalidContainer("invalid EBML element ID"));
    }
    let mut id = 0u32;
    for &b in &input[..len] {
        id = (id << 8) | u32::from(b);
    }
    Ok((id, len))
}

/// Reads an EBML element size (RFC 8794 §4.2): `None` is the reserved all-ones "unknown size".
pub(super) fn read_vint_len(input: &[u8]) -> Result<(Option<usize>, usize), MediaError> {
    let &first = input.first().ok_or(MediaError::Truncated("EBML size"))?;
    let len = first.leading_zeros() as usize + 1;
    if !(1..=8).contains(&len) || input.len() < len {
        return Err(MediaError::InvalidContainer("invalid EBML element size"));
    }
    let mask = (1u64 << (8 - len)) - 1;
    let mut val = u64::from(first) & mask;
    let all_ones = (1u64 << (len * 7)) - 1;
    for &b in &input[1..len] {
        val = (val << 8) | u64::from(b);
    }
    if val == all_ones {
        Ok((None, len))
    } else {
        let size = usize::try_from(val).map_err(|_| MediaError::LimitExceeded {
            what: "EBML element size",
            limit: usize::MAX as u64,
            actual: val,
        })?;
        Ok((Some(size), len))
    }
}

fn vint_data(input: &[u8], context: &'static str) -> Result<(u64, usize), MediaError> {
    let &first = input.first().ok_or(MediaError::Truncated(context))?;
    let len = first.leading_zeros() as usize + 1;
    if !(1..=8).contains(&len) || input.len() < len {
        return Err(MediaError::InvalidContainer("invalid EBML VINT"));
    }
    let mask = (1u64 << (8 - len)) - 1;
    let mut val = u64::from(first) & mask;
    for &b in &input[1..len] {
        val = (val << 8) | u64::from(b);
    }
    Ok((val, len))
}

/// Reads a VINT as unsigned `VINT_DATA` (RFC 8794 §4.3): element sizes, block track numbers.
pub(super) fn read_vint(input: &[u8], context: &'static str) -> Result<(u64, usize), MediaError> {
    vint_data(input, context)
}

/// Reads a Matroska *signed* VINT (RFC 9559 §10.3.3): `VINT_DATA - (2^((7 * n) - 1) - 1)`.
///
/// For `n = 1` the bias is 63, so `0xBF` is 0, `0x80` is -63 and `0xFE` is 64; the RFC's own
/// example codes the size delta -300 as the two-octet VINT `0x5E 0xD3` (7891 - 8191).
pub(super) fn read_signed_vint(
    input: &[u8],
    context: &'static str,
) -> Result<(i64, usize), MediaError> {
    let (val, len) = vint_data(input, context)?;
    let bias = (1i64 << (len * 7 - 1)) - 1;
    Ok((val as i64 - bias, len))
}

/// Big-endian unsigned integer of an element's payload, truncated to its low 64 bits.
pub(super) fn read_uint(bytes: &[u8]) -> u64 {
    let mut out = 0u64;
    for &b in bytes.iter().take(8) {
        out = (out << 8) | u64::from(b);
    }
    out
}

/// IEEE-754 float payload (4 or 8 octets); anything else reads as 0.0.
pub(super) fn read_float(bytes: &[u8]) -> f64 {
    match bytes.len() {
        4 => f64::from(f32::from_be_bytes([bytes[0], bytes[1], bytes[2], bytes[3]])),
        8 => f64::from_be_bytes(bytes.try_into().unwrap_or([0; 8])),
        _ => 0.0,
    }
}

/// Resolves one EBML element's payload inside its parent.
///
/// RFC 8794 §2.2 bounds every element by its parent's payload: a declared size past the
/// available bytes is `Truncated`, never a silently shorter element. An unknown size extends
/// to the end of the parent.
pub(super) fn payload_range(
    start: usize,
    size: Option<usize>,
    len: usize,
    context: &'static str,
) -> Result<std::ops::Range<usize>, MediaError> {
    match size {
        Some(size) => start
            .checked_add(size)
            .filter(|end| *end <= len)
            .map(|end| start..end)
            .ok_or(MediaError::Truncated(context)),
        None => Ok(start..len),
    }
}

#[cfg(test)]
mod tests {
    use super::{read_signed_vint, read_vint};

    #[test]
    fn signed_vint_maps_the_matroska_bias() {
        // RFC 9559 §10.3.3: subtract 2^((7 * n) - 1) - 1 from VINT_DATA.
        assert_eq!(read_signed_vint(&[0xBF], "test"), Ok((0, 1)));
        assert_eq!(read_signed_vint(&[0x9E], "test"), Ok((-33, 1)));
        assert_eq!(read_signed_vint(&[0x80], "test"), Ok((-63, 1)));
        assert_eq!(read_signed_vint(&[0xFF], "test"), Ok((64, 1)));
        assert_eq!(read_signed_vint(&[0x5E, 0xD3], "test"), Ok((-300, 2)));
        assert_eq!(read_signed_vint(&[0x40, 0x01], "test"), Ok((-8190, 2)));
    }

    #[test]
    fn unsigned_vint_keeps_the_raw_data() {
        assert_eq!(read_vint(&[0x81], "test"), Ok((1, 1)));
        assert_eq!(read_vint(&[0x40, 0x01], "test"), Ok((1, 2)));
        assert_eq!(read_vint(&[0xFF], "test"), Ok((127, 1)));
    }
}
