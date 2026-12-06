//! Unit tests for the BMP decoder.

use super::*;

use super::*;

/// Builds a 24-bit bottom-up `BM` bitmap of `width × height`.
fn bmp24(width: u32, height: u32, pixels: &[[u8; 3]]) -> Vec<u8> {
    let stride = dib_row_stride(24, width);
    let image_size = stride * height as usize;
    let pixel_offset = 14 + 40;
    let file_size = pixel_offset + image_size;
    let mut out = Vec::new();
    out.extend_from_slice(b"BM");
    out.extend_from_slice(&(file_size as u32).to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&(pixel_offset as u32).to_le_bytes());
    out.extend_from_slice(&40u32.to_le_bytes());
    out.extend_from_slice(&(width as i32).to_le_bytes());
    out.extend_from_slice(&(height as i32).to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&24u16.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&(image_size as u32).to_le_bytes());
    out.extend_from_slice(&2835u32.to_le_bytes());
    out.extend_from_slice(&2835u32.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    for row in (0..height as usize).rev() {
        let mut line = Vec::new();
        for column in 0..width as usize {
            let [r, g, b] = pixels[row * width as usize + column];
            line.extend_from_slice(&[b, g, r]);
        }
        line.resize(stride, 0);
        out.extend_from_slice(&line);
    }
    out
}

#[test]
fn a_24_bit_bitmap_decodes_bottom_up() {
    let bytes = bmp24(2, 1, &[[255, 0, 0], [0, 255, 0]]);
    let image = decode_bmp(&bytes, &PngLimits::default()).expect("decodes");
    assert_eq!(image.dimensions(), (2, 1));
    assert_eq!(&image.data[0..4], &[255, 0, 0, 255]);
    assert_eq!(&image.data[4..8], &[0, 255, 0, 255]);
}

#[test]
fn a_truncated_pixel_array_is_rejected() {
    let mut bytes = bmp24(4, 4, &[[1, 2, 3]; 16]);
    bytes.truncate(bytes.len() - 5);
    assert!(matches!(
        decode_bmp(&bytes, &PngLimits::default()),
        Err(ImageError::Truncated { .. })
    ));
}

#[test]
fn rle_compression_is_a_typed_unsupported_error() {
    let mut bytes = bmp24(1, 1, &[[0, 0, 0]]);
    // compression field lives at offset 14 + 16.
    bytes[30] = 1; // BI_RLE8
    assert!(matches!(
        decode_bmp(&bytes, &PngLimits::default()),
        Err(ImageError::UnsupportedFeature { .. })
    ));
}

#[test]
fn a_32_bit_bitmap_with_reserved_zero_alpha_is_opaque() {
    let width = 1u32;
    let height = 1u32;
    let pixel_offset = 14 + 40;
    let mut out = Vec::new();
    out.extend_from_slice(b"BM");
    out.extend_from_slice(&(pixel_offset as u32 + 4).to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&(pixel_offset as u32).to_le_bytes());
    out.extend_from_slice(&40u32.to_le_bytes());
    out.extend_from_slice(&(width as i32).to_le_bytes());
    out.extend_from_slice(&(height as i32).to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&32u16.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&4u32.to_le_bytes());
    out.extend_from_slice(&[0u8; 16]);
    out.extend_from_slice(&[0, 0, 255, 0]); // stored BGRA: red, reserved alpha = 0
    let image = decode_bmp(&out, &PngLimits::default()).expect("decodes");
    assert_eq!(&image.data[0..4], &[255, 0, 0, 255]);
}
