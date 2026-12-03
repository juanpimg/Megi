//! Repair for a WOFF2 `glyf` transform quirk in `woff2-patched` 0.4.
//!
//! The `overlapSimpleBitmap` of the WOFF2 `glyf` transform has
//! `(numGlyphs + 7) >> 3` bytes (W3C WOFF2 §5.2, " glyf table transform").
//! `woff2-patched` 0.4 instead rounds the length up to a 4-byte boundary
//! (`((numGlyphs + 31) >> 5) << 2`) and then reads past the end for glyph
//! counts that are not a multiple of 32 with a non-empty bitmap, producing
//! `Stream truncated`. Real variable web fonts (e.g. Roboto Flex with 269
//! glyphs, or a subset of Inter with 19) hit exactly that case.
//!
//! The fix is a container-level repair: pad the *transformed* `glyf` source
//! stream with zero bytes to the length the decoder expects, rewrite that
//! one `transformLength` in the table directory, and recompress the Brotli
//! stream. The reconstructed sfnt is unchanged, so no shaping logic is
//! affected. This is only attempted when the normal decode fails, and only
//! for fonts that actually declare an overlap bitmap.

use std::io::{Read, Write};

use super::{MAX_SFNT_BYTES, WOFF2_HEADER_LEN, be_u16, be_u32, read_base128};

/// Location and length of the transformed `glyf` table inside a WOFF2 file.
struct GlyfSource {
    offset: usize,
    length: usize,
    /// Byte range of `transformLength` in the table directory.
    transform_start: usize,
    transform_end: usize,
    compressed_start: usize,
    compressed_len: usize,
}

/// Encodes a `UIntBase128` (W3C WOFF2 §4.2).
fn write_base128(mut value: u32) -> Vec<u8> {
    let mut bytes = [0u8; 5];
    let mut start = 5;
    loop {
        start -= 1;
        bytes[start] = (value & 0x7F) as u8;
        value >>= 7;
        if value == 0 {
            break;
        }
    }
    for byte in bytes.iter_mut().take(4).skip(start) {
        *byte |= 0x80;
    }
    bytes[start..].to_vec()
}

/// Finds a transformed `glyf` table and the compressed stream bounds.
fn glyf_source(bytes: &[u8]) -> Option<GlyfSource> {
    if bytes.len() < WOFF2_HEADER_LEN || &bytes[..4] != b"wOF2" || &bytes[4..8] == b"ttcf" {
        return None;
    }
    let num_tables = be_u16(bytes, 12) as usize;
    let mut position = WOFF2_HEADER_LEN;
    let mut offset = 0usize;
    let mut found = None;
    for _ in 0..num_tables {
        let flags = *bytes.get(position)?;
        position += 1;
        let table_ref = flags & 0x3F;
        let version = flags & 0xC0;
        let tag: [u8; 4] = if table_ref == 0x3F {
            let raw = bytes.get(position..position + 4)?;
            position += 4;
            [raw[0], raw[1], raw[2], raw[3]]
        } else if table_ref == 10 {
            *b"glyf"
        } else if table_ref == 11 {
            *b"loca"
        } else {
            [0; 4]
        };
        let orig_length = read_base128(bytes, &mut position)? as usize;
        let null_transform = if &tag == b"glyf" || &tag == b"loca" {
            version == 0xC0
        } else {
            version == 0x00
        };
        let (length, transform_start, transform_end) = if null_transform {
            (orig_length, 0, 0)
        } else {
            let start = position;
            let length = read_base128(bytes, &mut position)? as usize;
            (length, start, position)
        };
        if &tag == b"glyf" && !null_transform {
            found = Some(GlyfSource {
                offset,
                length,
                transform_start,
                transform_end,
                compressed_start: 0,
                compressed_len: 0,
            });
        }
        offset = offset.checked_add(length)?;
        if offset > MAX_SFNT_BYTES {
            return None;
        }
    }
    let compressed_start = position;
    let compressed_len = be_u32(bytes, 20) as usize;
    if compressed_start.checked_add(compressed_len)? > bytes.len() {
        return None;
    }
    found.map(|mut glyf| {
        glyf.compressed_start = compressed_start;
        glyf.compressed_len = compressed_len;
        glyf
    })
}

/// Returns a repaired WOFF2 container when the `glyf` overlap bitmap needs
/// padding, or `None` when this font cannot or does not need repairing.
pub(super) fn repair_woff2_glyf_overlap(bytes: &[u8]) -> Option<Vec<u8>> {
    let glyf = glyf_source(bytes)?;
    let compressed =
        bytes.get(glyf.compressed_start..glyf.compressed_start + glyf.compressed_len)?;
    let mut raw = Vec::with_capacity(glyf.offset.min(MAX_SFNT_BYTES));
    let mut limited =
        brotli::Decompressor::new(compressed, 4096).take(MAX_SFNT_BYTES.saturating_add(1) as u64);
    let produced = std::io::copy(&mut limited, &mut raw).ok()?;
    if produced < glyf.offset as u64 || produced > MAX_SFNT_BYTES as u64 {
        return None;
    }

    let transformed = raw.get(glyf.offset..glyf.offset + glyf.length)?;
    if transformed.len() < 36 {
        return None;
    }
    let option_flags = be_u16(transformed, 2);
    if option_flags & 0x01 == 0 {
        return None;
    }
    let num_glyphs = be_u16(transformed, 4) as usize;
    let expected = ((num_glyphs + 31) >> 5) << 2; // woff2-patched 0.4
    let actual = (num_glyphs + 7) >> 3; // W3C WOFF2 §5.2
    let padding = expected.checked_sub(actual)?;
    if padding == 0 {
        return None;
    }

    let end = glyf.offset + glyf.length;
    raw.splice(end..end, std::iter::repeat_n(0u8, padding));
    let new_length = u32::try_from(glyf.length + padding).ok()?;
    let new_length_bytes = write_base128(new_length);

    let mut recompressed = Vec::new();
    {
        let mut writer = brotli::CompressorWriter::new(&mut recompressed, 4096, 5, 22);
        writer.write_all(&raw).ok()?;
        writer.flush().ok()?;
    }
    let compressed_size = u32::try_from(recompressed.len()).ok()?;

    let mut out = Vec::with_capacity(
        WOFF2_HEADER_LEN
            + glyf.transform_start
            + new_length_bytes.len()
            + (glyf.compressed_start - glyf.transform_end)
            + recompressed.len(),
    );
    out.extend_from_slice(&bytes[..WOFF2_HEADER_LEN]);
    out[20..24].copy_from_slice(&compressed_size.to_be_bytes());
    out.extend_from_slice(&bytes[WOFF2_HEADER_LEN..glyf.transform_start]);
    out.extend_from_slice(&new_length_bytes);
    out.extend_from_slice(&bytes[glyf.transform_end..glyf.compressed_start]);
    out.extend_from_slice(&recompressed);
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base128_round_trip() {
        for value in [0, 1, 127, 128, 16_204, 65_212, u32::MAX] {
            let encoded = write_base128(value);
            let mut position = 0;
            assert_eq!(read_base128(&encoded, &mut position), Some(value));
            assert_eq!(position, encoded.len());
        }
    }
}
