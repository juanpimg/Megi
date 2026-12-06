//! ICO / CUR decoding: one image out of a Windows icon container.
//!
//! An icon file is a directory of entries, each a small image (PNG or a
//! header-less BMP DIB). Browsers use it for favicons, so this decoder picks
//! the entry that will look best when scaled: the largest area, then the
//! highest bit depth, and decodes only that one.
//!
//! The format is documented in [Microsoft's ICONDIR structure][icon].
//! Cursor files (`type == 2`) share the container and are accepted: their
//! images decode identically (the hot spot is not part of the pixels).
//!
//! [icon]: https://learn.microsoft.com/en-us/windows/win32/menurc/icon-file-format

use crate::error::ImageError;
use crate::png::PngLimits;
use crate::{RgbaImage, bmp};

/// Maximum number of directory entries we accept.
const MAX_ICON_ENTRIES: usize = 256;

/// One directory entry of an icon container.
struct Entry {
    width: u32,
    height: u32,
    bit_count: u16,
    bytes: u32,
    offset: u32,
}

/// Decodes the best image of an `ICO`/`CUR` container.
pub(crate) fn decode_ico(bytes: &[u8], limits: &PngLimits) -> Result<RgbaImage, ImageError> {
    if bytes.len() < 6 {
        return Err(ImageError::Truncated {
            context: "ico directory",
        });
    }
    let reserved = u16::from_le_bytes([bytes[0], bytes[1]]);
    let kind = u16::from_le_bytes([bytes[2], bytes[3]]);
    let count = usize::from(u16::from_le_bytes([bytes[4], bytes[5]]));
    if reserved != 0 || !matches!(kind, 1 | 2) {
        return Err(ImageError::InvalidSignature);
    }
    if count == 0 {
        return Err(ImageError::InvalidData {
            reason: "ico container has no entries",
        });
    }
    if count > MAX_ICON_ENTRIES {
        return Err(ImageError::LimitExceeded {
            what: "ico entries",
            limit: MAX_ICON_ENTRIES as u64,
            actual: count as u64,
        });
    }
    let mut best: Option<Entry> = None;
    for index in 0..count {
        let start = 6 + index * 16;
        let entry = bytes.get(start..start + 16).ok_or(ImageError::Truncated {
            context: "ico directory",
        })?;
        // A zero width/height byte means 256 pixels.
        let width = if entry[0] == 0 {
            256
        } else {
            u32::from(entry[0])
        };
        let height = if entry[1] == 0 {
            256
        } else {
            u32::from(entry[1])
        };
        let bit_count = u16::from_le_bytes([entry[6], entry[7]]);
        let bytes_in_resource = u32::from_le_bytes([entry[8], entry[9], entry[10], entry[11]]);
        let offset = u32::from_le_bytes([entry[12], entry[13], entry[14], entry[15]]);
        let candidate = Entry {
            width,
            height,
            bit_count,
            bytes: bytes_in_resource,
            offset,
        };
        let better = match &best {
            None => true,
            Some(current) => {
                let area = u64::from(candidate.width) * u64::from(candidate.height);
                let current_area = u64::from(current.width) * u64::from(current.height);
                area > current_area
                    || (area == current_area && candidate.bit_count > current.bit_count)
            }
        };
        if better {
            best = Some(candidate);
        }
    }
    let entry = best.ok_or(ImageError::InvalidData {
        reason: "ico container has no entries",
    })?;
    let start = entry.offset as usize;
    let end = start
        .checked_add(entry.bytes as usize)
        .ok_or(ImageError::Truncated {
            context: "ico entry",
        })?;
    let data = bytes.get(start..end).ok_or(ImageError::Truncated {
        context: "ico entry data",
    })?;
    if data.starts_with(&crate::PNG_SIGNATURE) {
        crate::png::decode_png(data, limits)
    } else {
        bmp::decode_ico_dib(data, limits)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A 1×1 32-bit icon: one BMP DIB entry plus its (empty) AND mask.
    fn one_pixel_icon(alpha: u8) -> Vec<u8> {
        let dib = {
            let mut dib = Vec::new();
            dib.extend_from_slice(&40u32.to_le_bytes()); // header size
            dib.extend_from_slice(&1i32.to_le_bytes()); // width
            dib.extend_from_slice(&2i32.to_le_bytes()); // height = XOR + AND
            dib.extend_from_slice(&1u16.to_le_bytes()); // planes
            dib.extend_from_slice(&32u16.to_le_bytes()); // bpp
            dib.extend_from_slice(&0u32.to_le_bytes()); // BI_RGB
            dib.extend_from_slice(&4u32.to_le_bytes()); // image size
            dib.extend_from_slice(&[0u8; 16]); // ppm + palette fields
            dib.extend_from_slice(&[10, 20, 30, alpha]); // BGRA pixel
            dib.extend_from_slice(&[0u8; 4]); // AND mask row (1 px, padded)
            dib
        };
        let mut out = Vec::new();
        out.extend_from_slice(&[0, 0, 1, 0, 1, 0]); // ICONDIR: one icon
        out.extend_from_slice(&[1, 1, 0, 0]); // 1×1, no palette
        out.extend_from_slice(&1u16.to_le_bytes()); // planes
        out.extend_from_slice(&32u16.to_le_bytes()); // bpp
        out.extend_from_slice(&(dib.len() as u32).to_le_bytes());
        out.extend_from_slice(&22u32.to_le_bytes()); // offset
        out.extend_from_slice(&dib);
        out
    }

    #[test]
    fn a_one_pixel_icon_decodes_with_its_alpha() {
        let icon = one_pixel_icon(128);
        let image = decode_ico(&icon, &PngLimits::default()).expect("decodes");
        assert_eq!(image.dimensions(), (1, 1));
        assert_eq!(&image.data[0..4], &[30, 20, 10, 128]);
    }

    #[test]
    fn an_entry_past_the_end_of_the_file_is_rejected() {
        let mut icon = one_pixel_icon(255);
        icon.truncate(icon.len() - 4);
        assert!(matches!(
            decode_ico(&icon, &PngLimits::default()),
            Err(ImageError::Truncated { .. })
        ));
    }

    #[test]
    fn an_empty_directory_is_rejected() {
        let bytes = [0u8, 0, 1, 0, 0, 0];
        assert!(matches!(
            decode_ico(&bytes, &PngLimits::default()),
            Err(ImageError::InvalidData { .. })
        ));
    }

    #[test]
    fn the_largest_entry_wins() {
        // Two entries: a 1×1 and a 2×2, the second first in the directory.
        let small = one_pixel_icon(1);
        let big_pixels = {
            let mut dib = Vec::new();
            dib.extend_from_slice(&40u32.to_le_bytes());
            dib.extend_from_slice(&2i32.to_le_bytes());
            dib.extend_from_slice(&4i32.to_le_bytes());
            dib.extend_from_slice(&1u16.to_le_bytes());
            dib.extend_from_slice(&32u16.to_le_bytes());
            dib.extend_from_slice(&[0u8; 20]);
            dib.extend_from_slice(&[0u8; 16]); // two rows of two BGRA pixels
            dib.extend_from_slice(&[0u8; 8]); // mask rows
            dib
        };
        let mut out = Vec::new();
        out.extend_from_slice(&[0, 0, 1, 0, 2, 0]);
        out.extend_from_slice(&[1, 1, 0, 0]);
        out.extend_from_slice(&[1u16.to_le_bytes(), 8u16.to_le_bytes()].concat());
        out.extend_from_slice(&(small.len() as u32 - 22).to_le_bytes());
        out.extend_from_slice(&38u32.to_le_bytes());
        out.extend_from_slice(&[2, 2, 0, 0]);
        out.extend_from_slice(&[1u16.to_le_bytes(), 32u16.to_le_bytes()].concat());
        out.extend_from_slice(&(big_pixels.len() as u32).to_le_bytes());
        out.extend_from_slice(&(38u32 + (small.len() as u32 - 22)).to_le_bytes());
        out.extend_from_slice(&small[22..]);
        out.extend_from_slice(&big_pixels);
        let image = decode_ico(&out, &PngLimits::default()).expect("decodes");
        assert_eq!(image.dimensions(), (2, 2));
    }
}
