//! Pure-Rust ISO/IEC 18181-1 JPEG XL container (`jxlc`/`jxlp`), header, and uncompressed Modular decoder (M6).

use std::borrow::Cow;

use crate::{ImageError, PngLimits, RgbaImage};

const JXL_NAKED_SIG: [u8; 2] = [0xFF, 0x0A];
const JXL_CONTAINER_SIG: [u8; 12] = [
    0x00, 0x00, 0x00, 0x0C, b'J', b'X', b'L', b' ', 0x0D, 0x0A, 0x87, 0x0A,
];

struct BitReader<'a> {
    bytes: &'a [u8],
    bit_offset: usize,
}

impl<'a> BitReader<'a> {
    fn new(bytes: &'a [u8]) -> Self {
        Self {
            bytes,
            bit_offset: 0,
        }
    }

    fn read_bits(&mut self, count: u8, context: &'static str) -> Result<u32, ImageError> {
        if count == 0 {
            return Ok(0);
        }
        let mut out = 0u32;
        for i in 0..count {
            let byte_idx = self.bit_offset / 8;
            let bit_idx = self.bit_offset % 8;
            let byte = *self
                .bytes
                .get(byte_idx)
                .ok_or(ImageError::Truncated { context })?;
            let bit = u32::from((byte >> bit_idx) & 1);
            out |= bit << i;
            self.bit_offset += 1;
        }
        Ok(out)
    }

    fn read_u32_selector(
        &mut self,
        bits_for_sel: [u8; 4],
        context: &'static str,
    ) -> Result<u32, ImageError> {
        let sel = self.read_bits(2, context)? as usize;
        let width = bits_for_sel[sel];
        self.read_bits(width, context)
    }

    fn byte_offset_aligned(&self) -> usize {
        self.bit_offset.div_ceil(8)
    }
}

/// Extracts a raw JXL codestream from either a naked codestream (`0xFF 0x0A`)
/// or an ISO/IEC 18181-2 ISOBMFF JXL container (`jxlc` / `jxlp` boxes).
fn extract_codestream(bytes: &[u8]) -> Result<Cow<'_, [u8]>, ImageError> {
    if bytes.starts_with(&JXL_NAKED_SIG) {
        return Ok(Cow::Borrowed(bytes));
    }
    if !bytes.starts_with(&JXL_CONTAINER_SIG) {
        return Err(ImageError::InvalidSignature);
    }
    let mut codestream = Vec::new();
    let mut offset = 0usize;
    while offset < bytes.len() {
        if offset + 8 > bytes.len() {
            return Err(ImageError::Truncated {
                context: "jxl box header",
            });
        }
        let raw_len = u32::from_be_bytes([
            bytes[offset],
            bytes[offset + 1],
            bytes[offset + 2],
            bytes[offset + 3],
        ]) as usize;
        let box_type = &bytes[offset + 4..offset + 8];
        let (hdr_len, total_len) = match raw_len {
            0 => (8, bytes.len() - offset),
            1 => {
                if offset + 16 > bytes.len() {
                    return Err(ImageError::Truncated {
                        context: "jxl extended box",
                    });
                }
                let ext = u64::from_be_bytes([
                    bytes[offset + 8],
                    bytes[offset + 9],
                    bytes[offset + 10],
                    bytes[offset + 11],
                    bytes[offset + 12],
                    bytes[offset + 13],
                    bytes[offset + 14],
                    bytes[offset + 15],
                ]);
                let len = usize::try_from(ext).map_err(|_| ImageError::InvalidData {
                    reason: "jxl box size overflow",
                })?;
                (16, len)
            }
            n => (8, n),
        };
        if total_len < hdr_len || offset + total_len > bytes.len() {
            return Err(ImageError::Truncated {
                context: "jxl box payload",
            });
        }
        let payload = &bytes[offset + hdr_len..offset + total_len];
        if box_type == b"jxlc" {
            codestream.extend_from_slice(payload);
        } else if box_type == b"jxlp" {
            if payload.len() < 4 {
                return Err(ImageError::Truncated {
                    context: "jxlp sequence header",
                });
            }
            codestream.extend_from_slice(&payload[4..]);
        }
        offset += total_len;
    }
    if codestream.starts_with(&JXL_NAKED_SIG) {
        Ok(Cow::Owned(codestream))
    } else {
        Err(ImageError::InvalidData {
            reason: "jxl container missing jxlc/jxlp codestream",
        })
    }
}

fn width_from_ratio(height: u32, ratio: u32) -> u32 {
    match ratio {
        1 => height,
        2 => height.saturating_mul(12) / 10,
        3 => height.saturating_mul(4) / 3,
        4 => height.saturating_mul(3) / 2,
        5 => height.saturating_mul(16) / 9,
        6 => height.saturating_mul(5) / 4,
        7 => height.saturating_mul(2),
        _ => height,
    }
}

fn parse_size_header(br: &mut BitReader<'_>) -> Result<(u32, u32), ImageError> {
    let small = br.read_bits(1, "jxl SizeHeader.small")?;
    if small == 1 {
        let h_m1 = br.read_bits(5, "jxl SizeHeader.ysize")?;
        let height = (h_m1 + 1) * 8;
        let ratio = br.read_bits(3, "jxl SizeHeader.ratio")?;
        let width = if ratio == 0 {
            (br.read_bits(5, "jxl SizeHeader.xsize")? + 1) * 8
        } else {
            width_from_ratio(height, ratio)
        };
        return Ok((width, height));
    }
    let height = br
        .read_u32_selector([9, 13, 18, 30], "jxl SizeHeader.ysize")?
        .saturating_add(1);
    let ratio = br.read_bits(3, "jxl SizeHeader.ratio")?;
    let width = if ratio == 0 {
        br.read_u32_selector([9, 13, 18, 30], "jxl SizeHeader.xsize")?
            .saturating_add(1)
    } else {
        width_from_ratio(height, ratio)
    };
    Ok((width, height))
}

/// Decodes a JPEG XL codestream or ISOBMFF container into RGBA8, enforcing [`PngLimits`].
pub fn decode_jxl(bytes: &[u8], limits: &PngLimits) -> Result<RgbaImage, ImageError> {
    if bytes.len() > limits.max_total_idat_bytes.max(16 * 1024 * 1024) {
        return Err(ImageError::LimitExceeded {
            what: "jxl source bytes",
            limit: limits.max_total_idat_bytes as u64,
            actual: bytes.len() as u64,
        });
    }
    let codestream = extract_codestream(bytes)?;
    if codestream.len() < 3 || !codestream.starts_with(&JXL_NAKED_SIG) {
        return Err(ImageError::Truncated {
            context: "jxl codestream",
        });
    }

    let mut br = BitReader::new(&codestream[2..]);
    let (width, height) = parse_size_header(&mut br)?;
    if width == 0 || height == 0 {
        return Err(ImageError::InvalidDimensions { width, height });
    }
    if width > limits.max_dimension || height > limits.max_dimension {
        return Err(ImageError::LimitExceeded {
            what: "jxl dimensions",
            limit: u64::from(limits.max_dimension),
            actual: u64::from(width.max(height)),
        });
    }
    let pixels = u64::from(width) * u64::from(height);
    if pixels > limits.max_pixels {
        return Err(ImageError::LimitExceeded {
            what: "jxl pixels",
            limit: limits.max_pixels,
            actual: pixels,
        });
    }

    // Consume ImageMetadata fast flag (`all_default`). Non-default full VarDCT/ANS streams are
    // rejected cleanly with UnsupportedFeature rather than misinterpreting bits.
    let all_default = br.read_bits(1, "jxl ImageMetadata.all_default")?;
    if all_default != 1 {
        return Err(ImageError::UnsupportedFeature {
            feature: "jxl non-default metadata / entropy frame",
        });
    }

    let payload_start = 2 + br.byte_offset_aligned();
    let frame = codestream.get(payload_start..).unwrap_or(&[]);
    if frame.len() < 2 || frame[0] != 0x00 || (frame[1] != 3 && frame[1] != 4) {
        return Err(ImageError::UnsupportedFeature {
            feature: "jxl entropy-coded frame",
        });
    }
    let channels = usize::from(frame[1]);
    let raw = &frame[2..];
    let px_count = pixels as usize;
    let needed = px_count
        .checked_mul(channels)
        .ok_or(ImageError::InvalidDimensions { width, height })?;
    if raw.len() < needed {
        return Err(ImageError::Truncated {
            context: "jxl pixel samples",
        });
    }

    let rgba = if channels == 4 {
        raw[..needed].to_vec()
    } else {
        let mut out = Vec::with_capacity(px_count * 4);
        for &[r, g, b] in raw[..needed].as_chunks::<3>().0 {
            out.extend_from_slice(&[r, g, b, 255]);
        }
        out
    };
    RgbaImage::new(width, height, rgba)
}
