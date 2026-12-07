//! Clip-stack bookkeeping and pixmap exports.

#[allow(unused_imports)]
use super::*;

impl Pixmap {
    /// Intersection of the clip stack with the pixmap bounds, in px, or `None`
    /// when the visible area is empty.
    pub(crate) fn clip_rect(&self) -> Option<Rect> {
        // Running intersection is maintained on push (issue #651), so this is O(1).
        // A `None` entry means "empty clip" (fail closed), never "no clip".
        let running = match self.clip_stack.last() {
            Some(Some((_, running))) => *running,
            Some(None) => return None,
            None => Rect::new(0.0, 0.0, self.width as f32, self.height as f32),
        };
        let x0 = running.x;
        let y0 = running.y;
        let x1 = running.x + running.width;
        let y1 = running.y + running.height;
        if x0 >= x1 || y0 >= y1 {
            None
        } else {
            Some(Rect::new(x0, y0, x1 - x0, y1 - y0))
        }
    }

    /// Integer pixel bounds (exclusive upper) for pixel-center clip semantics,
    /// used by glyph mask blending.
    pub(crate) fn clip_pixel_bounds(&self) -> Option<(i32, i32, i32, i32)> {
        let clip = self.clip_rect()?;
        let x_lo = (clip.x - 0.5).ceil() as i32;
        let y_lo = (clip.y - 0.5).ceil() as i32;
        let x_hi = (clip.x + clip.width - 0.5).ceil() as i32;
        let y_hi = (clip.y + clip.height - 0.5).ceil() as i32;
        if x_lo >= x_hi || y_lo >= y_hi {
            None
        } else {
            Some((x_lo, y_lo, x_hi, y_hi))
        }
    }

    /// True when (x, y) falls outside any active clip rectangle.
    pub(crate) fn is_clipped(&self, x: u32, y: u32) -> bool {
        self.clip_rect().is_none_or(|clip| {
            let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
            px < clip.x || py < clip.y || px >= clip.x + clip.width || py >= clip.y + clip.height
        })
    }

    /// Pushes a clipping boundary onto the stack, maintaining the running
    /// intersection incrementally (O(1) per push).
    ///
    /// #1712: there is deliberately no depth cap that changes the meaning of a
    /// push. Every push narrows (or at worst preserves) the current clip, so the
    /// stack cannot make content escape an `overflow:hidden` ancestor. Layout
    /// already bounds nesting depth, so the stack cannot grow without limit.
    pub fn push_clip(&mut self, rect: Rect) {
        let current = match self.clip_stack.last() {
            Some(Some((_, running))) => *running,
            Some(None) => return, // already empty: pushing cannot widen it
            None => Rect::new(0.0, 0.0, self.width as f32, self.height as f32),
        };
        let x0 = current.x.max(rect.x);
        let y0 = current.y.max(rect.y);
        let x1 = (current.x + current.width).min(rect.x + rect.width);
        let y1 = (current.y + current.height).min(rect.y + rect.height);
        let running = Rect::new(x0, y0, (x1 - x0).max(0.0), (y1 - y0).max(0.0));
        self.clip_stack.push(Some((rect, running)));
    }

    /// Pops the top clipping boundary; popping an empty stack is a safe no-op.
    pub fn pop_clip(&mut self) {
        self.clip_stack.pop();
    }

    /// Exports the pixmap into standard Netpbm P6 (binary PPM) format.
    ///
    /// Transparent pixels are blended over a white `#FFFFFF` canvas.
    pub fn to_ppm(&self) -> Vec<u8> {
        let header = format!("P6\n{} {}\n255\n", self.width, self.height);
        let pixel_bytes = (self.width as usize) * (self.height as usize) * 3;
        let mut bytes = Vec::with_capacity(header.len() + pixel_bytes);
        bytes.extend_from_slice(header.as_bytes());

        for pixel in &self.pixels {
            let (r, g, b) = if pixel.a == 255 {
                (pixel.r, pixel.g, pixel.b)
            } else if pixel.a == 0 {
                (255, 255, 255)
            } else {
                let a = pixel.a as u32;
                let inv_a = 255 - a;
                let r = ((pixel.r as u32 * a + 255 * inv_a) / 255) as u8;
                let g = ((pixel.g as u32 * a + 255 * inv_a) / 255) as u8;
                let b = ((pixel.b as u32 * a + 255 * inv_a) / 255) as u8;
                (r, g, b)
            };
            bytes.push(r);
            bytes.push(g);
            bytes.push(b);
        }

        bytes
    }

    /// Exports the pixmap as raw row-major RGBA bytes (4 bytes per pixel).
    ///
    /// This is the canonical deterministic representation used by golden-image
    /// tests: it is independent of the PNG encoder and of any metadata.
    pub fn to_rgba_bytes(&self) -> Vec<u8> {
        let mut bytes = Vec::with_capacity(self.pixels.len() * 4);
        for pixel in &self.pixels {
            // Capacity is pre-reserved; four pushes avoid the per-pixel slice
            // bookkeeping of `extend_from_slice`.
            bytes.push(pixel.r);
            bytes.push(pixel.g);
            bytes.push(pixel.b);
            bytes.push(pixel.a);
        }
        bytes
    }

    /// Encodes the pixmap as a valid PNG file (8-bit RGBA, color type 6).
    ///
    /// See [`crate::png`] for the dependency-free encoding strategy and its
    /// size trade-off. A zero-sized pixmap yields an empty vector.
    pub fn to_png(&self) -> Vec<u8> {
        png::encode_pixels(self.width, self.height, &self.pixels)
    }

    /// Explicit-RGBA variant of [`Pixmap::to_png`], kept as a named API so
    /// callers can state the assumed pixel format.
    pub fn to_png_rgba(&self) -> Vec<u8> {
        self.to_png()
    }

    /// Pushes a transform onto the stack (composes with the current one).
    pub fn push_transform(&mut self, matrix: [f32; 6]) {
        let current = self.current_transform();
        let composed = compose_transform(&current, &matrix);
        self.transform_stack.push(composed);
    }

    /// Pops the top transform.
    pub fn pop_transform(&mut self) {
        self.transform_stack.pop();
    }

    /// Returns the current (top) transform, or identity.
    pub fn current_transform(&self) -> [f32; 6] {
        self.transform_stack
            .last()
            .copied()
            .unwrap_or([1.0, 0.0, 0.0, 1.0, 0.0, 0.0])
    }

    /// Applies the current transform to a rect (AABB for rotate/scale).
    pub fn transform_rect(&self, rect: Rect) -> Rect {
        let m = self.current_transform();
        if m == [1.0, 0.0, 0.0, 1.0, 0.0, 0.0] {
            return rect;
        }
        let corners = [
            (
                m[0] * rect.x + m[2] * rect.y + m[4],
                m[1] * rect.x + m[3] * rect.y + m[5],
            ),
            (
                m[0] * (rect.x + rect.width) + m[2] * rect.y + m[4],
                m[1] * (rect.x + rect.width) + m[3] * rect.y + m[5],
            ),
            (
                m[0] * rect.x + m[2] * (rect.y + rect.height) + m[4],
                m[1] * rect.x + m[3] * (rect.y + rect.height) + m[5],
            ),
            (
                m[0] * (rect.x + rect.width) + m[2] * (rect.y + rect.height) + m[4],
                m[1] * (rect.x + rect.width) + m[3] * (rect.y + rect.height) + m[5],
            ),
        ];
        let xs: Vec<f32> = corners.iter().map(|p| p.0).collect();
        let ys: Vec<f32> = corners.iter().map(|p| p.1).collect();
        let min_x = xs.iter().cloned().fold(f32::INFINITY, f32::min);
        let max_x = xs.iter().cloned().fold(f32::NEG_INFINITY, f32::max);
        let min_y = ys.iter().cloned().fold(f32::INFINITY, f32::min);
        let max_y = ys.iter().cloned().fold(f32::NEG_INFINITY, f32::max);
        Rect::new(
            min_x,
            min_y,
            (max_x - min_x).max(0.0),
            (max_y - min_y).max(0.0),
        )
    }
}

/// Composes two 2x3 affine matrices: result = a * b.
pub(crate) fn compose_transform(a: &[f32; 6], b: &[f32; 6]) -> [f32; 6] {
    [
        a[0] * b[0] + a[2] * b[1],
        a[1] * b[0] + a[3] * b[1],
        a[0] * b[2] + a[2] * b[3],
        a[1] * b[2] + a[3] * b[3],
        a[0] * b[4] + a[2] * b[5] + a[4],
        a[1] * b[4] + a[3] * b[5] + a[5],
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    const MAX_CLIP_DEPTH: usize = 256;

    #[test]
    fn clip_survives_depth_limit() {
        // #1712: the sentinel pushed at the old depth cap used to mean "no clip",
        // letting content paint outside every overflow:hidden ancestor.
        let mut pixmap = Pixmap::new(4, 4);
        for _ in 0..=MAX_CLIP_DEPTH {
            pixmap.push_clip(Rect::new(0.0, 0.0, 1.0, 1.0));
        }
        let clip = pixmap.clip_rect().expect("the clip must not be disabled");
        assert_eq!(clip, Rect::new(0.0, 0.0, 1.0, 1.0));
        assert!(pixmap.is_clipped(3, 3));
    }
}
