use megi_webview::paint::Pixmap;

pub const PIXEL_FORMAT: &str = "0RGB";

pub const WHITE_0RGB: u32 = 0x00FF_FFFF;

pub const MAX_FRAMEBUFFER_PIXELS: usize = (megi_webview::render::MAX_VIEWPORT_DIMENSION as usize)
    * (megi_webview::render::MAX_VIEWPORT_DIMENSION as usize);

pub fn expected_buffer_len(width: u32, height: u32) -> Option<usize> {
    let len = (width as usize).checked_mul(height as usize)?;
    (len <= MAX_FRAMEBUFFER_PIXELS).then_some(len)
}

pub fn pixmap_to_0rgb(pixmap: &Pixmap) -> Vec<u32> {
    pixmap
        .pixels
        .iter()
        .map(|pixel| rgba_to_0rgb(pixel.r, pixel.g, pixel.b))
        .collect()
}

#[inline]
pub(crate) fn rgba_to_0rgb(r: u8, g: u8, b: u8) -> u32 {
    (u32::from(r) << 16) | (u32::from(g) << 8) | u32::from(b)
}

pub fn blank_frame(len: usize) -> Vec<u32> {
    vec![WHITE_0RGB; len]
}

#[cfg(test)]
mod unit_tests {
    use super::*;
    use megi_webview::paint::Color;

    #[test]
    fn converts_rgba_to_0rgb() {
        let mut pixmap = Pixmap::new(2, 1);
        pixmap.set_pixel(0, 0, Color::new(0x12, 0x34, 0x56, 0xFF));
        pixmap.set_pixel(1, 0, Color::new(0xFF, 0x00, 0x00, 0x80));
        let converted = pixmap_to_0rgb(&pixmap);
        assert_eq!(converted, vec![0x0012_3456, 0x00FF_0000]);
    }

    #[test]
    fn converts_a_filled_frame() {
        let mut pixmap = Pixmap::new(4, 3);
        for y in 0..3 {
            for x in 0..4 {
                pixmap.set_pixel(x, y, Color::WHITE);
            }
        }
        let converted = pixmap_to_0rgb(&pixmap);
        assert_eq!(converted.len(), 12);
        assert!(converted.iter().all(|&pixel| pixel == WHITE_0RGB));
    }

    #[test]
    fn buffer_lengths_are_checked() {
        assert_eq!(expected_buffer_len(800, 600), Some(480_000));
        let max = megi_webview::render::MAX_VIEWPORT_DIMENSION;
        assert_eq!(
            expected_buffer_len(max, max),
            Some((max as usize) * (max as usize)),
            "the renderer's maximum surface is accepted"
        );

        assert_eq!(expected_buffer_len(u32::MAX, u32::MAX), None);
        assert_eq!(expected_buffer_len(u32::MAX, 2), None);
        assert_eq!(expected_buffer_len(max, max + 1), None);
        assert_eq!(blank_frame(3), vec![WHITE_0RGB; 3]);
    }

    #[test]
    fn format_is_documented_as_0rgb() {
        assert_eq!(PIXEL_FORMAT, "0RGB");
    }
}
