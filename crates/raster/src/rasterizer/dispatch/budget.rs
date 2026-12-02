#[allow(unused_imports)]
use super::*;

pub(crate) struct PaintBudget {
    pub(crate) depth: usize,
    pub(crate) pixels: usize,

    pub(crate) flatten: bool,

    pub(crate) flatten_depth: usize,
}

impl PaintBudget {
    pub(crate) fn enter(&mut self, width: u32, height: u32) -> bool {
        self.enter_buffers(width, height, 1)
    }

    pub(crate) fn enter_buffers(&mut self, width: u32, height: u32, buffers: usize) -> bool {
        let per_buffer = (width as usize).saturating_mul(height as usize);
        let pixels = per_buffer.saturating_mul(buffers.max(1));

        if per_buffer > MAX_ROUNDED_GROUP_PIXELS
            || self.depth >= MAX_OFFSCREEN_GROUP_DEPTH
            || self.pixels.saturating_add(pixels) > MAX_OFFSCREEN_PIXELS
        {
            return false;
        }
        self.depth += 1;
        self.pixels += pixels;
        true
    }

    pub(crate) fn with_flattened<R>(&mut self, paint: impl FnOnce(&mut Self) -> R) -> R {
        let previous = std::mem::replace(&mut self.flatten, true);
        let result = paint(self);
        self.flatten = previous;
        result
    }

    pub(crate) fn reserve_shadow(&mut self, pixels: usize) -> Option<ShadowPermit<'_>> {
        let charged = pixels.saturating_mul(SHADOW_SCRATCH_COPIES);
        if self.pixels.saturating_add(charged) > MAX_OFFSCREEN_PIXELS {
            return None;
        }
        self.pixels += charged;
        Some(ShadowPermit {
            budget: self,
            charged,
        })
    }

    pub(crate) fn leave(&mut self, width: u32, height: u32) {
        self.leave_buffers(width, height, 1);
    }

    pub(crate) fn leave_buffers(&mut self, width: u32, height: u32, buffers: usize) {
        self.depth = self.depth.saturating_sub(1);
        self.pixels = self.pixels.saturating_sub(
            (width as usize)
                .saturating_mul(height as usize)
                .saturating_mul(buffers.max(1)),
        );
    }
}

pub(crate) struct ShadowPermit<'a> {
    pub(crate) budget: &'a mut PaintBudget,
    pub(crate) charged: usize,
}

impl ShadowPermit<'_> {
    #[cfg(test)]
    pub(crate) fn charged(&self) -> usize {
        self.charged
    }
}

impl Drop for ShadowPermit<'_> {
    fn drop(&mut self) {
        self.budget.pixels = self.budget.pixels.saturating_sub(self.charged);
    }
}

pub(crate) const MAX_OFFSCREEN_GROUP_DEPTH: usize = 32;

pub(crate) const MAX_OFFSCREEN_PIXELS: usize = 64 * 1024 * 1024;

pub(crate) const SHADOW_SCRATCH_COPIES: usize = 4;

pub(crate) const MAX_FLATTEN_DEPTH: usize = 8;

pub(crate) fn shift(rect: Rect, dx: f32, dy: f32) -> Rect {
    Rect::new(rect.x + dx, rect.y + dy, rect.width, rect.height)
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn paint_opacity_group(
    pixmap: &mut Pixmap,
    rect: Rect,
    opacity: f32,
    items: &[DisplayItem],
    cache: &mut TextCache,
    font_database: &FontDatabase,
    dx: f32,
    dy: f32,
    budget: &mut PaintBudget,
) {
    let opacity = opacity.clamp(0.0, 1.0);
    if opacity <= 0.0 || items.is_empty() {
        return;
    }
    let rect = shift(rect, dx, dy);
    let Some(clip) = pixmap.clip_rect() else {
        return;
    };
    let x0 = rect.x.max(clip.x).max(0.0).floor() as i64;
    let y0 = rect.y.max(clip.y).max(0.0).floor() as i64;
    let x1 = ((rect.x + rect.width)
        .min(clip.x + clip.width)
        .min(pixmap.width as f32))
    .ceil() as i64;
    let y1 = ((rect.y + rect.height)
        .min(clip.y + clip.height)
        .min(pixmap.height as f32))
    .ceil() as i64;
    if x0 >= x1 || y0 >= y1 {
        return;
    }
    let (bx0, by0) = (x0 as i32, y0 as i32);
    let (width, height) = ((x1 - x0) as u32, (y1 - y0) as u32);
    if !budget.enter(width, height) {
        budget.with_flattened(|budget| {
            paint_items(pixmap, items, cache, font_database, dx, dy, budget)
        });
        return;
    }

    let mut offscreen = Pixmap::new(width, height);
    paint_items(
        &mut offscreen,
        items,
        cache,
        font_database,
        dx - bx0 as f32,
        dy - by0 as f32,
        budget,
    );

    let stride = pixmap.width as usize;
    let off_stride = offscreen.width as usize;
    for y in 0..height {
        let dst_row = (by0 as usize + y as usize) * stride + bx0 as usize;
        let src_row = y as usize * off_stride;
        for x in 0..width {
            let src = offscreen.pixels[src_row + x as usize];
            if src.a == 0 {
                continue;
            }
            let alpha = (f32::from(src.a) * opacity).round().clamp(0.0, 255.0) as u8;
            if alpha == 0 {
                continue;
            }
            let dst = pixmap.pixels[dst_row + x as usize];
            pixmap.pixels[dst_row + x as usize] =
                blend_over(dst, with_alpha(src, u32::from(alpha)));
        }
    }
    budget.leave(width, height);
}
