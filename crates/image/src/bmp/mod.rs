//! BMP (Windows Bitmap) decoding: uncompressed and bit-field pixel arrays.
//!
//! ## Scope
//!
//! Microsoft's [Bitmap Storage] format is a small file header followed by a
//! DIB header whose size selects the layout. This decoder accepts:
//!
//! - `BITMAPCOREHEADER` (12 bytes), `BITMAPINFOHEADER` (40), V2/V3 (52/56),
//!   V4 (108) and V5 (124);
//! - 1, 4 and 8 bits per pixel (paletted), 16 (5-5-5 or bit fields), 24 and
//!   32 bits per pixel (BGRA);
//! - `BI_RGB` and `BI_BITFIELDS` compression;
//! - bottom-up and top-down (negative height) rows.
//!
//! `BI_RLE8`/`BI_RLE4` run-length bitmaps and embedded `BI_JPEG`/`BI_PNG`
//! payloads are rejected with [`ImageError::UnsupportedFeature`]; they are
//! rare on the web.
//!
//! [Bitmap Storage]: https://learn.microsoft.com/en-us/windows/win32/gdi/bitmap-storage
//!
//! ## Alpha
//!
//! 32-bit `BI_RGB` bitmaps have a fourth byte that the format calls reserved:
//! most encoders write zero there. Per common practice (and Microsoft's own
//! note that the byte is unused), if every alpha byte is zero the image is
//! treated as opaque; otherwise the alpha channel is honoured.

use crate::error::ImageError;
use crate::png::PngLimits;
use crate::{RgbaImage, rgba_len};

/// Little-endian reader over the bitmap bytes.
struct Reader<'a> {
    bytes: &'a [u8],
    offset: usize,
}

impl<'a> Reader<'a> {
    const fn new(bytes: &'a [u8], offset: usize) -> Self {
        Self { bytes, offset }
    }

    fn u8(&mut self) -> Result<u8, ImageError> {
        let byte = *self.bytes.get(self.offset).ok_or(ImageError::Truncated {
            context: "bmp header",
        })?;
        self.offset += 1;
        Ok(byte)
    }

    fn u16(&mut self) -> Result<u16, ImageError> {
        let low = self.u8()?;
        let high = self.u8()?;
        Ok(u16::from(low) | u16::from(high) << 8)
    }

    fn u32(&mut self) -> Result<u32, ImageError> {
        let low = u32::from(self.u16()?);
        let high = u32::from(self.u16()?);
        Ok(low | high << 16)
    }

    fn i32(&mut self) -> Result<i32, ImageError> {
        Ok(self.u32()? as i32)
    }
}

/// Channel masks of a 16/32-bit direct-colour bitmap.
#[derive(Clone, Copy, Debug)]
struct Masks {
    red: u32,
    green: u32,
    blue: u32,
    alpha: Option<u32>,
}

/// One parsed DIB header plus the pixel-array geometry.
struct Dib {
    width: u32,
    height: u32,
    top_down: bool,
    bits_per_pixel: u16,
    compression: u32,
    palette: Vec<[u8; 3]>,
    masks: Masks,
    pixel_offset: usize,
}

/// Decodes a complete `BM` file.
pub(crate) fn decode_bmp(bytes: &[u8], limits: &PngLimits) -> Result<RgbaImage, ImageError> {
    if !bytes.starts_with(b"BM") {
        return Err(ImageError::InvalidSignature);
    }
    let mut reader = Reader::new(bytes, 10);
    let pixel_offset = reader.u32().map_err(|_| ImageError::Truncated {
        context: "bmp file header",
    })? as usize;
    let dib = decode_dib(bytes, 14, limits, pixel_offset, false)?;
    composite(bytes, &dib)
}

/// Decodes the DIB of an ICO entry (no `BM` file header, doubled height).
///
/// The ICO height field counts the XOR bitmap *and* the AND mask, so the
/// visible height is half of it. The AND mask after the pixel array marks
/// transparent pixels for icons that carry no alpha channel.
pub(crate) fn decode_ico_dib(bytes: &[u8], limits: &PngLimits) -> Result<RgbaImage, ImageError> {
    let dib = decode_dib(bytes, 0, limits, 0, true)?;
    let mut image = composite(bytes, &dib)?;
    // The AND mask is 1 bit per pixel, rows padded to 32 bits, after the XOR data.
    let stride = ((dib.width as usize).div_ceil(32)) * 4;
    let xor_len = dib_row_stride(dib.bits_per_pixel, dib.width) * dib.height as usize;
    let mask_start = dib.pixel_offset + xor_len;
    if dib.bits_per_pixel == 32 && image_has_alpha(&image) {
        // An icon with a real alpha channel: the mask is redundant (and often zero).
        return Ok(image);
    }
    for row in 0..dib.height as usize {
        let source_row = if dib.top_down {
            row
        } else {
            dib.height as usize - 1 - row
        };
        let base = mask_start + source_row * stride;
        for column in 0..dib.width as usize {
            let Some(byte) = bytes.get(base + column / 8) else {
                return Err(ImageError::Truncated {
                    context: "ico and mask",
                });
            };
            let transparent = byte >> (7 - column % 8) & 1 == 1;
            if transparent {
                let index = (row * dib.width as usize + column) * 4;
                image.data[index + 3] = 0;
            }
        }
    }
    Ok(image)
}

/// True when any pixel carries a non-zero alpha byte.
fn image_has_alpha(image: &RgbaImage) -> bool {
    image
        .data
        .as_chunks::<4>()
        .0
        .iter()
        .any(|pixel| pixel[3] != 0)
}

/// Rows of a bitmap are padded to a 4-byte boundary.
fn dib_row_stride(bits_per_pixel: u16, width: u32) -> usize {
    ((width as usize * bits_per_pixel as usize).div_ceil(32)) * 4
}

/// Parses the DIB header at `start` and validates it against `limits`.
///
/// `pixel_offset` is the file-header offset of the pixel array (0 when the
/// caller starts the pixel data right after the palette, as ICO does).
/// `double_height` halves the declared ICO height.
fn decode_dib(
    bytes: &[u8],
    start: usize,
    limits: &PngLimits,
    pixel_offset: usize,
    double_height: bool,
) -> Result<Dib, ImageError> {
    let mut reader = Reader::new(bytes, start);
    let header_size = reader.u32()?;
    let (width, raw_height, bits_per_pixel, compression, colors_used, palette_entry_len) =
        match header_size {
            12 => {
                let width = u32::from(reader.u16()?);
                // The core header's height is unsigned; the info header's is signed
                // (negative means top-down), so both are carried as i32.
                let height = i32::from(reader.u16()?);
                let _planes = reader.u16()?;
                let bpp = reader.u16()?;
                (width, height, bpp, 0, 0, 3)
            }
            40 | 52 | 56 | 108 | 124 => {
                let width = reader.i32()?;
                let height = reader.i32()?;
                let _planes = reader.u16()?;
                let bpp = reader.u16()?;
                let compression = reader.u32()?;
                let _image_size = reader.u32()?;
                let _x_ppm = reader.u32()?;
                let _y_ppm = reader.u32()?;
                let colors_used = reader.u32()?;
                let _important = reader.u32()?;
                if width <= 0 {
                    return Err(ImageError::InvalidDimensions {
                        width: width.max(0) as u32,
                        height: height.unsigned_abs(),
                    });
                }
                (width as u32, height, bpp, compression, colors_used, 4)
            }
            other => {
                return Err(ImageError::UnsupportedFeature {
                    feature: if other == 64 {
                        "bmp os/2 v2 header"
                    } else {
                        "bmp dib header size"
                    },
                });
            }
        };
    let top_down = raw_height < 0;
    let mag = raw_height.unsigned_abs();
    let height = if double_height { mag / 2 } else { mag };
    if width == 0 || height == 0 {
        return Err(ImageError::InvalidDimensions { width, height });
    }
    if width > limits.max_dimension || height > limits.max_dimension {
        return Err(ImageError::LimitExceeded {
            what: "bmp dimension",
            limit: u64::from(limits.max_dimension),
            actual: u64::from(width.max(height)),
        });
    }
    let pixels = u64::from(width) * u64::from(height);
    if pixels > limits.max_pixels {
        return Err(ImageError::LimitExceeded {
            what: "bmp pixels",
            limit: limits.max_pixels,
            actual: pixels,
        });
    }
    if !matches!(bits_per_pixel, 1 | 4 | 8 | 16 | 24 | 32) {
        return Err(ImageError::UnsupportedFeature {
            feature: "bmp bit depth",
        });
    }
    if !matches!(compression, 0 | 3) {
        return Err(ImageError::UnsupportedFeature {
            feature: match compression {
                1 | 2 => "bmp rle compression",
                4 => "bmp embedded jpeg",
                5 => "bmp embedded png",
                _ => "bmp compression",
            },
        });
    }
    if compression == 3 && !matches!(bits_per_pixel, 16 | 32) {
        return Err(ImageError::InvalidData {
            reason: "BI_BITFIELDS requires 16 or 32 bits per pixel",
        });
    }

    // Palette entries follow the header (and, for BI_BITFIELDS on a 40-byte
    // header, the three/four masks).
    let mut cursor = start + header_size as usize;
    let mut masks = default_masks(bits_per_pixel);
    if header_size >= 108 {
        // V4/V5 header: masks live inside the header at offsets 40..56.
        let mut mask_reader = Reader::new(bytes, start + 40);
        masks = Masks {
            red: mask_reader.u32()?,
            green: mask_reader.u32()?,
            blue: mask_reader.u32()?,
            alpha: Some(mask_reader.u32()?).filter(|mask| *mask != 0),
        };
    } else if compression == 3 {
        let mut mask_reader = Reader::new(bytes, cursor);
        masks = Masks {
            red: mask_reader.u32()?,
            green: mask_reader.u32()?,
            blue: mask_reader.u32()?,
            alpha: None,
        };
        cursor += 12;
        if header_size >= 56 {
            masks.alpha = Some(mask_reader.u32()?).filter(|mask| *mask != 0);
            cursor += 4;
        }
    }

    let mut palette = Vec::new();
    if bits_per_pixel <= 8 {
        let max_entries = 1usize << bits_per_pixel;
        let entries = if colors_used == 0 {
            max_entries
        } else {
            (colors_used as usize).min(max_entries)
        };
        // A palette shorter than the declared size is truncated rather than fatal:
        // indices past it paint black (common practice for broken encoders).
        for _ in 0..entries {
            let mut entry = [0u8; 3];
            for channel in &mut entry {
                *channel = bytes.get(cursor).copied().unwrap_or(0);
                cursor += 1;
            }
            // Skip the reserved byte of a BITMAPINFOHEADER palette entry.
            if palette_entry_len == 4 {
                cursor += 1;
            }
            palette.push([entry[2], entry[1], entry[0]]); // stored BGR
        }
    }

    let pixel_offset = if pixel_offset == 0 {
        cursor
    } else {
        pixel_offset
    };
    Ok(Dib {
        width,
        height,
        top_down,
        bits_per_pixel,
        compression,
        palette,
        masks,
        pixel_offset,
    })
}

/// Default masks: 5-5-5 for 16-bit BI_RGB, BGRA byte order otherwise.
fn default_masks(bits_per_pixel: u16) -> Masks {
    match bits_per_pixel {
        16 => Masks {
            red: 0x7C00,
            green: 0x03E0,
            blue: 0x001F,
            alpha: None,
        },
        32 => Masks {
            red: 0x00FF_0000,
            green: 0x0000_FF00,
            blue: 0x0000_00FF,
            alpha: Some(0xFF00_0000),
        },
        _ => Masks {
            red: 0,
            green: 0,
            blue: 0,
            alpha: None,
        },
    }
}

/// Extracts a channel value scaled to 0..=255.
fn channel(value: u32, mask: u32) -> u8 {
    if mask == 0 {
        return 0;
    }
    let shift = mask.trailing_zeros();
    let raw = (value & mask) >> shift;
    let max = mask >> shift;
    // Scale to 8 bits rounding, so 5-bit 31 becomes 255.
    ((u64::from(raw) * 255 + u64::from(max) / 2) / u64::from(max)) as u8
}

/// Turns the parsed geometry plus the pixel array into RGBA.
fn composite(bytes: &[u8], dib: &Dib) -> Result<RgbaImage, ImageError> {
    let width = dib.width as usize;
    let height = dib.height as usize;
    let stride = dib_row_stride(dib.bits_per_pixel, dib.width);
    let needed = stride
        .checked_mul(height)
        .and_then(|size| size.checked_add(dib.pixel_offset))
        .ok_or(ImageError::InvalidDimensions {
            width: dib.width,
            height: dib.height,
        })?;
    if needed > bytes.len() {
        return Err(ImageError::Truncated {
            context: "bmp pixel data",
        });
    }
    let mut data = vec![0u8; rgba_len(dib.width, dib.height)?];
    let mut any_alpha = false;
    for row in 0..height {
        let source_row = if dib.top_down { row } else { height - 1 - row };
        let row_start = dib.pixel_offset + source_row * stride;
        let row_bytes = &bytes[row_start..row_start + stride];
        for column in 0..width {
            let [r, g, b, a] = pixel_at(dib, row_bytes, column);
            any_alpha |= a != 0;
            let out = (row * width + column) * 4;
            data[out..out + 4].copy_from_slice(&[r, g, b, a]);
        }
    }
    if dib.bits_per_pixel == 32 && !any_alpha {
        // All-zero alpha: the fourth byte is the reserved field, not transparency.
        for pixel in data.as_chunks_mut::<4>().0 {
            pixel[3] = 255;
        }
    }
    RgbaImage::new(dib.width, dib.height, data)
}

/// Reads one pixel of a row.
fn pixel_at(dib: &Dib, row: &[u8], column: usize) -> [u8; 4] {
    match dib.bits_per_pixel {
        1 | 4 | 8 => {
            let bits = u32::from(dib.bits_per_pixel);
            let bit_index = column * bits as usize;
            let byte = row.get(bit_index / 8).copied().unwrap_or(0);
            let shift = 8 - bits as usize - bit_index % 8;
            let index = usize::from((byte >> shift) & ((1u16 << bits) - 1) as u8);
            let entry = dib.palette.get(index).copied().unwrap_or([0, 0, 0]);
            [entry[0], entry[1], entry[2], 255]
        }
        16 => {
            let value = u16::from_le_bytes([
                row.get(column * 2).copied().unwrap_or(0),
                row.get(column * 2 + 1).copied().unwrap_or(0),
            ]);
            let value = u32::from(value);
            [
                channel(value, dib.masks.red),
                channel(value, dib.masks.green),
                channel(value, dib.masks.blue),
                dib.masks.alpha.map_or(255, |mask| channel(value, mask)),
            ]
        }
        24 => {
            let base = column * 3;
            let b = row.get(base).copied().unwrap_or(0);
            let g = row.get(base + 1).copied().unwrap_or(0);
            let r = row.get(base + 2).copied().unwrap_or(0);
            [r, g, b, 255]
        }
        32 => {
            let value = u32::from_le_bytes([
                row.get(column * 4).copied().unwrap_or(0),
                row.get(column * 4 + 1).copied().unwrap_or(0),
                row.get(column * 4 + 2).copied().unwrap_or(0),
                row.get(column * 4 + 3).copied().unwrap_or(0),
            ]);
            // BI_RGB 32-bit stores BGRA: the default masks already map it.
            let _ = dib.compression;
            [
                channel(value, dib.masks.red),
                channel(value, dib.masks.green),
                channel(value, dib.masks.blue),
                dib.masks.alpha.map_or(255, |mask| channel(value, mask)),
            ]
        }
        _ => [0, 0, 0, 0],
    }
}

#[cfg(test)]
mod tests;
