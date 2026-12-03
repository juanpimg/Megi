//! Fast RGBA viewport slicing and clamped vertical scroll helpers for `megi-rune`.

#[cfg(test)]
use rune::Pixels;

/// Extracts the visible `[scroll_y .. scroll_y + viewport_h]` RGBA slice from a full-page buffer
/// and uploads it to `Pixels`, returning the uploaded `(width, height)`.
#[cfg(test)]
pub(crate) fn upload_visible_slice(
    target: &Pixels,
    full_rgba: &[u8],
    content_w: u32,
    content_h: u32,
    viewport_h: u32,
    scroll_y: f32,
) -> (u32, u32) {
    if content_w == 0 || content_h == 0 || full_rgba.is_empty() {
        return (content_w, content_h);
    }
    let slice_h = viewport_h.max(1).min(content_h);
    let max_y = content_h.saturating_sub(slice_h);
    let start_row = (scroll_y.round().max(0.0) as u32).min(max_y);
    let row_bytes = (content_w as usize).saturating_mul(4);
    let start_byte = (start_row as usize).saturating_mul(row_bytes);
    let total_bytes = (slice_h as usize).saturating_mul(row_bytes);
    let end_byte = start_byte.saturating_add(total_bytes).min(full_rgba.len());
    if start_byte >= end_byte {
        return (content_w, slice_h);
    }
    let actual_h = ((end_byte - start_byte) / row_bytes) as u32;
    if actual_h == 0 {
        return (content_w, slice_h);
    }
    target.set(
        content_w,
        actual_h,
        full_rgba[start_byte..end_byte].to_vec(),
    );
    (content_w, actual_h)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slice_clamps_scroll_and_extracts_exact_rows() {
        let w = 2u32;
        let h = 4u32;
        // Each row has a distinct red channel = row index.
        let mut rgba = Vec::with_capacity((w * h * 4) as usize);
        for row in 0..h {
            for _ in 0..w {
                rgba.extend_from_slice(&[row as u8, 0, 0, 255]);
            }
        }
        let px = Pixels::new();
        let (sw, sh) = upload_visible_slice(&px, &rgba, w, h, 2, 1.0);
        assert_eq!((sw, sh), (2, 2));
        let (_, _, bytes) = px.to_rgba().unwrap();
        assert_eq!(bytes[0], 1); // row 1
        assert_eq!(bytes[8], 2); // row 2

        // Over-scrolling clamps to max_y = 2 (rows 2 and 3).
        let (sw, sh) = upload_visible_slice(&px, &rgba, w, h, 2, 999.0);
        assert_eq!((sw, sh), (2, 2));
        let (_, _, bytes) = px.to_rgba().unwrap();
        assert_eq!(bytes[0], 2);
        assert_eq!(bytes[8], 3);
    }
}
