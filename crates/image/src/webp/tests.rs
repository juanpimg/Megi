#[allow(unused_imports)]
use super::*;

#[cfg(test)]
mod alpha_tests {
    use super::*;
    use crate::decode;
    use std::path::Path;

    #[test]
    fn compressed_alpha_uses_vp8l_green_channel() {
        // WebP Container Spec §"Alpha": compression method 1 stores an implicit
        // dimension VP8L stream and the alpha lives in its green channel (#2368).
        let path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures/webp/v8l_alpha.webp");
        let bytes = std::fs::read(path).expect("VP8L fixture");
        let vp8l = find_chunk(&bytes, b"VP8L").expect("VP8L chunk");
        let expected = decode(&bytes).expect("VP8L decode");
        let mut image = RgbaImage::new(8, 8, vec![255u8; 8 * 8 * 4]).expect("opaque image");
        let mut payload = vec![0x01]; // compression=1, filtering=0
        payload.extend_from_slice(&vp8l[5..]); // drop signature + 4-byte VP8L header
        apply_alpha_plane(&mut image, &payload, &PngLimits::default()).expect("compressed ALPH");
        for y in 0..8 {
            for x in 0..8 {
                assert_eq!(
                    image.pixel(x, y).expect("pixel")[3],
                    expected.pixel(x, y).expect("expected")[1],
                    "alpha at ({x},{y})"
                );
            }
        }
    }
}

#[cfg(test)]
mod palette_tests {
    use super::*;

    #[test]
    pub(crate) fn out_of_range_palette_indices_are_rejected() {
        let palette = vec![0xFF00_00FFu32];
        let valid = Transform::Indexing {
            width: 1,
            height: 1,
            bits: 0,
            palette: palette.clone(),
        };
        assert_eq!(valid.apply(vec![0]).expect("index 0"), vec![0xFF00_00FF]);
        let invalid = Transform::Indexing {
            width: 1,
            height: 1,
            bits: 0,
            palette,
        };
        match invalid.apply(vec![1 << 8]) {
            Err(ImageError::InvalidData { reason }) => {
                assert!(reason.contains("palette index out of range"), "{reason}");
            }
            other => panic!("expected InvalidData, got {other:?}"),
        }
    }
}

#[cfg(test)]
mod animated_frame_budget_tests {
    use super::*;

    #[test]
    pub(crate) fn aggregate_decoded_frame_budget_is_enforced() {
        // A 512x512 RGBA canvas is 1 MiB; 256 frames exactly fill the 256 MiB budget.
        let canvas = 512 * 512 * 4;
        assert!(check_animated_frame_budget(0, canvas).is_ok());
        assert!(check_animated_frame_budget(255, canvas).is_ok());
        assert!(matches!(
            check_animated_frame_budget(256, canvas),
            Err(ImageError::LimitExceeded { .. })
        ));
    }

    #[test]
    pub(crate) fn aggregate_frame_budget_does_not_overflow_on_saturating_sizes() {
        assert!(matches!(
            check_animated_frame_budget(usize::MAX, usize::MAX),
            Err(ImageError::LimitExceeded { .. })
        ));
    }
}
