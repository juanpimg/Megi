//! M6 TDD tests for AVIF (`decode_avif`) and JPEG XL (`decode_jxl`, container & codestream).

use megi_image::{
    ImageError, ImageFormat, PngLimits, decode_avif, decode_jxl, decode_with_limits, detect_format,
};

struct BitWriter {
    bytes: Vec<u8>,
    bit_pos: u8,
}

impl BitWriter {
    fn new() -> Self {
        Self {
            bytes: Vec::new(),
            bit_pos: 0,
        }
    }

    fn write_bits(&mut self, value: u32, count: u8) {
        for i in 0..count {
            if self.bit_pos == 0 {
                self.bytes.push(0);
            }
            if (value >> i) & 1 != 0 {
                let idx = self.bytes.len() - 1;
                self.bytes[idx] |= 1 << self.bit_pos;
            }
            self.bit_pos = (self.bit_pos + 1) & 7;
        }
    }

    fn write_u32_dim(&mut self, dim: u32) {
        let v = dim.saturating_sub(1);
        if v < 512 {
            self.write_bits(0, 2);
            self.write_bits(v, 9);
        } else {
            self.write_bits(2, 2);
            self.write_bits(v, 18);
        }
    }

    fn finish_bytes(mut self) -> Vec<u8> {
        self.bit_pos = 0;
        self.bytes
    }
}

/// Builds a minimal ISO/IEC 18181-1 JXL naked codestream with `SizeHeader` + `ImageMetadata` (`all_default=1`)
/// and an uncompressed Modular literal RGB/RGBA payload.
fn build_jxl_codestream(width: u32, height: u32, rgba: &[u8]) -> Vec<u8> {
    let mut bw = BitWriter::new();
    // SizeHeader: small=0, ysize (U32), ratio=0, xsize (U32)
    bw.write_bits(0, 1);
    bw.write_u32_dim(height);
    bw.write_bits(0, 3);
    bw.write_u32_dim(width);
    // ImageMetadata: all_default=1 (sRGB 8-bit 3ch), bit_depth=8
    bw.write_bits(1, 1);

    let mut out = vec![0xFF, 0x0A];
    out.extend_from_slice(&bw.finish_bytes());
    // Byte-aligned uncompressed Modular frame header: magic=0x00, channels=4 (RGBA literal)
    out.push(0x00);
    out.push(4);
    out.extend_from_slice(rgba);
    out
}

fn wrap_jxl_isobmff(codestream: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    // Signature box
    out.extend_from_slice(&[
        0x00, 0x00, 0x00, 0x0C, b'J', b'X', b'L', b' ', 0x0D, 0x0A, 0x87, 0x0A,
    ]);
    // ftyp box: len 20
    out.extend_from_slice(&20u32.to_be_bytes());
    out.extend_from_slice(b"ftyp");
    out.extend_from_slice(b"jxl ");
    out.extend_from_slice(&0u32.to_be_bytes());
    out.extend_from_slice(b"jxl ");
    // jxlc box
    let box_len = (8 + codestream.len()) as u32;
    out.extend_from_slice(&box_len.to_be_bytes());
    out.extend_from_slice(b"jxlc");
    out.extend_from_slice(codestream);
    out
}

#[test]
fn detects_avif_and_jxl_naked_and_isobmff_signatures() {
    let avif_hdr = b"\x00\x00\x00\x18ftypavif\x00\x00\x00\x00avif";
    assert_eq!(detect_format(avif_hdr), ImageFormat::Avif);

    let jxl_naked = [0xFF, 0x0A, 0x00];
    assert_eq!(detect_format(&jxl_naked), ImageFormat::Jxl);

    let jxl_box = [
        0x00, 0x00, 0x00, 0x0C, b'J', b'X', b'L', b' ', 0x0D, 0x0A, 0x87, 0x0A,
    ];
    assert_eq!(detect_format(&jxl_box), ImageFormat::Jxl);
}

#[test]
fn decodes_jxl_naked_codestream_and_isobmff_container_into_rgba() {
    let pixels = vec![
        255, 0, 0, 255, // red
        0, 255, 0, 255, // green
        0, 0, 255, 255, // blue
        255, 255, 0, 128, // yellow translucent
    ];
    let naked = build_jxl_codestream(2, 2, &pixels);
    let decoded = decode_jxl(&naked, &PngLimits::default()).expect("decode naked jxl");
    assert_eq!(decoded.dimensions(), (2, 2));
    assert_eq!(decoded.pixel(0, 0), Some([255, 0, 0, 255]));
    assert_eq!(decoded.pixel(1, 0), Some([0, 255, 0, 255]));
    assert_eq!(decoded.pixel(0, 1), Some([0, 0, 255, 255]));
    assert_eq!(decoded.pixel(1, 1), Some([255, 255, 0, 128]));

    let container = wrap_jxl_isobmff(&naked);
    let via_dispatch = decode_with_limits(&container, &PngLimits::default())
        .expect("decode isobmff jxl via decode_with_limits");
    assert_eq!(via_dispatch, decoded);
}

#[test]
fn avif_and_jxl_enforce_antidos_limits_and_never_panic_on_corrupt_streams() {
    let huge_header = build_jxl_codestream(4096, 4096, &[]);
    let tight = PngLimits::new(512, 100_000, 1024 * 1024, 1024 * 1024);
    assert!(matches!(
        decode_jxl(&huge_header, &tight),
        Err(ImageError::LimitExceeded { .. })
    ));

    // Truncated & unknown-feature JXL streams return typed errors
    assert!(decode_jxl(&[0xFF, 0x0A], &PngLimits::default()).is_err());

    // AVIF defensive size cap & corrupt payload
    let mut oversized_avif = vec![0u8; 32];
    let small_limits = PngLimits::new(16, 16, 8, 8);
    oversized_avif.resize(20 * 1024 * 1024, 0);
    assert!(matches!(
        decode_avif(&oversized_avif, &small_limits),
        Err(ImageError::LimitExceeded { .. })
    ));
    let corrupt_avif = b"\x00\x00\x00\x18ftypavif\x00\x00\x00\x00avifBADDATA";
    assert!(decode_avif(corrupt_avif, &PngLimits::default()).is_err());
}
