use super::*;

#[derive(Clone, Copy, Debug)]
pub struct NativeWidgetContent<'a> {
    pub kind: crate::forms::FormControlKind,
    pub text: &'a str,
    pub checked: bool,
    pub caret: Option<usize>,
    pub disabled: bool,
}

/// Draws a native-style widget overlay (focus/selection frame) at a page-CSS rectangle.
/// The rectangle is mapped to physical pixels using the chrome offset and scroll, matching
/// the hit-testing path, so the overlay lines up with the painted control.
///
/// Only the widget's small local patch is allocated and composited — never the whole
/// framebuffer (#2197).
pub fn draw_native_widget(
    dest: &mut [u32],
    dest_width: u32,
    dest_height: u32,
    scale: f32,
    scroll_y: u32,
    rect: crate::links::CssRect,
    visual: crate::forms::WidgetVisual,
) {
    draw_native_widget_inner(
        dest,
        dest_width,
        dest_height,
        scale,
        scroll_y,
        rect,
        visual,
        None,
        0,
        super::band_pixels(false, f64::from(scale), dest_height),
    );
}

#[allow(clippy::too_many_arguments)]
pub fn draw_native_widget_with_offset(
    dest: &mut [u32],
    dest_width: u32,
    dest_height: u32,
    scale: f32,
    scroll_y: u32,
    rect: crate::links::CssRect,
    visual: crate::forms::WidgetVisual,
    dest_x_offset: u32,
) {
    draw_native_widget_inner(
        dest,
        dest_width,
        dest_height,
        scale,
        scroll_y,
        rect,
        visual,
        None,
        dest_x_offset,
        super::band_pixels(false, f64::from(scale), dest_height),
    );
}

#[allow(clippy::too_many_arguments)]
pub fn draw_native_widget_with_content(
    dest: &mut [u32],
    dest_width: u32,
    dest_height: u32,
    scale: f32,
    scroll_y: u32,
    rect: crate::links::CssRect,
    visual: crate::forms::WidgetVisual,
    content: NativeWidgetContent<'_>,
) {
    draw_native_widget_inner(
        dest,
        dest_width,
        dest_height,
        scale,
        scroll_y,
        rect,
        visual,
        Some(content),
        0,
        super::band_pixels(false, f64::from(scale), dest_height),
    );
}

#[allow(clippy::too_many_arguments)]
pub fn draw_native_widget_with_content_with_offset(
    dest: &mut [u32],
    dest_width: u32,
    dest_height: u32,
    scale: f32,
    scroll_y: u32,
    rect: crate::links::CssRect,
    visual: crate::forms::WidgetVisual,
    content: NativeWidgetContent<'_>,
    dest_x_offset: u32,
    chrome_y_px: u32,
) {
    draw_native_widget_inner(
        dest,
        dest_width,
        dest_height,
        scale,
        scroll_y,
        rect,
        visual,
        Some(content),
        dest_x_offset,
        chrome_y_px,
    );
}

#[allow(clippy::too_many_arguments)]
fn draw_native_widget_inner(
    dest: &mut [u32],
    dest_width: u32,
    dest_height: u32,
    scale: f32,
    scroll_y: u32,
    rect: crate::links::CssRect,
    visual: crate::forms::WidgetVisual,
    content: Option<NativeWidgetContent<'_>>,
    dest_x_offset: u32,
    chrome_y_px: u32,
) {
    if dest_width == 0 || dest_height == 0 || rect.width <= 0.0 || rect.height <= 0.0 {
        return;
    }
    let scale = if scale.is_finite() && scale > 0.0 {
        scale
    } else {
        1.0
    };
    let screen_x = dest_x_offset as f32 + rect.x * scale;

    let screen_y = chrome_y_px as f32 + (rect.y - scroll_y as f32) * scale;
    let (patch_w, patch_h) = native_widgets::widget_patch_size(rect, scale, visual.focus_ring);
    let pad = if visual.focus_ring {
        native_widgets::FOCUS_RING_PAD * scale
    } else {
        0.0
    };

    let left = (screen_x - pad).floor().max(0.0);
    let top = (screen_y - pad).floor().max(0.0);
    let right = (left + patch_w as f32).min(dest_width as f32);
    let bottom = (top + patch_h as f32).min(dest_height as f32);
    if right <= left || bottom <= top {
        return;
    }
    let patch_width = (right - left) as u32;
    let patch_height = (bottom - top) as u32;
    let mut pixmap = Pixmap::new(patch_width, patch_height);

    let local = crate::links::CssRect::new(
        (screen_x - left) / scale,
        (screen_y - top) / scale,
        rect.width,
        rect.height,
    );
    native_widgets::paint_native_widget(&mut pixmap, local, scale, visual);
    if let Some(content) = content {
        native_widgets::paint_native_widget_content(&mut pixmap, local, scale, content);
    }

    for row in 0..patch_height {
        let source_start = (row * patch_width) as usize;
        let dest_start = ((top as u32 + row) * dest_width + left as u32) as usize;
        let dest_end = dest_start + patch_width as usize;
        if dest_end > dest.len() {
            break;
        }
        for column in 0..patch_width {
            let color = pixmap.pixels[source_start + column as usize];
            if color.a == 255 {
                dest[dest_start + column as usize] =
                    crate::convert::rgba_to_0rgb(color.r, color.g, color.b);
            }
        }
    }
}
