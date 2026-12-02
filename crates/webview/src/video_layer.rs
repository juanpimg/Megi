//! Independent 60 fps video layer compositor and fullscreen letterboxer (`YT-4`).

use std::collections::BTreeMap;

use megi_display::Color;
use megi_raster::Pixmap;

const NANOS_PER_SECOND: u64 = 1_000_000_000;

/// Target integer rectangle inside a viewport `Pixmap`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct VideoLayerRect {
    x: u32,
    y: u32,
    width: u32,
    height: u32,
}

impl VideoLayerRect {
    /// Creates a target composition rectangle.
    #[must_use]
    pub const fn new(x: u32, y: u32, width: u32, height: u32) -> Self {
        Self {
            x,
            y,
            width,
            height,
        }
    }

    /// Computes a centered, aspect-preserving letterboxed rectangle inside `(container_w, container_h)`.
    #[must_use]
    pub fn fit_aspect_contained(
        container_w: u32,
        container_h: u32,
        video_w: u32,
        video_h: u32,
    ) -> Self {
        if container_w == 0 || container_h == 0 || video_w == 0 || video_h == 0 {
            return Self::new(0, 0, container_w, container_h);
        }
        let cw = u64::from(container_w);
        let ch = u64::from(container_h);
        let vw = u64::from(video_w);
        let vh = u64::from(video_h);
        if cw.saturating_mul(vh) > vw.saturating_mul(ch) {
            let scaled_w = (ch.saturating_mul(vw) / vh).min(cw) as u32;
            let x = container_w.saturating_sub(scaled_w) / 2;
            Self::new(x, 0, scaled_w, container_h)
        } else {
            let scaled_h = (cw.saturating_mul(vh) / vw).min(ch) as u32;
            let y = container_h.saturating_sub(scaled_h) / 2;
            Self::new(0, y, container_w, scaled_h)
        }
    }

    #[must_use]
    pub const fn x(&self) -> u32 {
        self.x
    }

    #[must_use]
    pub const fn y(&self) -> u32 {
        self.y
    }

    #[must_use]
    pub const fn width(&self) -> u32 {
        self.width
    }

    #[must_use]
    pub const fn height(&self) -> u32 {
        self.height
    }
}

/// Decoded RGBA8 video frame ready for zero-relayout composition.
#[derive(Clone, Debug, PartialEq)]
pub struct UploadedVideoFrame {
    width: u32,
    height: u32,
    pts_secs: f64,
    rgba: Vec<u8>,
}

impl UploadedVideoFrame {
    /// Validates `rgba.len() == width * height * 4` and builds an owned frame.
    #[must_use]
    pub fn new(width: u32, height: u32, pts_secs: f64, rgba: Vec<u8>) -> Option<Self> {
        let expected = (width as usize)
            .checked_mul(height as usize)?
            .checked_mul(4)?;
        if width == 0 || height == 0 || rgba.len() != expected {
            return None;
        }
        Some(Self {
            width,
            height,
            pts_secs,
            rgba,
        })
    }

    #[must_use]
    pub const fn width(&self) -> u32 {
        self.width
    }

    #[must_use]
    pub const fn height(&self) -> u32 {
        self.height
    }

    #[must_use]
    pub const fn pts_secs(&self) -> f64 {
        self.pts_secs
    }

    #[must_use]
    pub fn rgba(&self) -> &[u8] {
        &self.rgba
    }
}

/// 60 fps (or configurable rate) monotonic frame pacer for video presentation.
#[derive(Clone, Debug)]
pub struct FramePacer {
    target_fps: u32,
    interval_ns: u64,
    last_present_ns: Option<u64>,
    presented_count: u64,
    dropped_count: u64,
}

impl FramePacer {
    /// Creates a frame pacer targeting `target_fps` Hz (clamped `1..=240`).
    #[must_use]
    pub const fn new(target_fps: u32) -> Self {
        let fps = if target_fps == 0 {
            1
        } else if target_fps > 240 {
            240
        } else {
            target_fps
        };
        Self {
            target_fps: fps,
            interval_ns: NANOS_PER_SECOND / (fps as u64),
            last_present_ns: None,
            presented_count: 0,
            dropped_count: 0,
        }
    }

    #[must_use]
    pub const fn target_fps(&self) -> u32 {
        self.target_fps
    }

    #[must_use]
    pub const fn interval_ns(&self) -> u64 {
        self.interval_ns
    }

    #[must_use]
    pub const fn presented_count(&self) -> u64 {
        self.presented_count
    }

    #[must_use]
    pub const fn dropped_count(&self) -> u64 {
        self.dropped_count
    }

    /// Returns `true` when `now_ns` reaches or exceeds the next target vsync boundary.
    #[must_use]
    pub const fn should_present(&self, now_ns: u64) -> bool {
        match self.last_present_ns {
            None => true,
            Some(prev) => now_ns.saturating_sub(prev) >= self.interval_ns,
        }
    }

    /// Records a presented frame timestamp.
    pub fn record_presented(&mut self, now_ns: u64) {
        self.last_present_ns = Some(now_ns);
        self.presented_count = self.presented_count.saturating_add(1);
    }

    /// Records a late or throttled dropped frame.
    pub fn record_dropped(&mut self) {
        self.dropped_count = self.dropped_count.saturating_add(1);
    }
}

#[derive(Clone, Debug)]
struct VideoLayerEntry {
    rect: VideoLayerRect,
    frame: Option<UploadedVideoFrame>,
}

/// Manages active `<video>` compositor layers, 60 fps pacing, and fullscreen state.
#[derive(Clone, Debug)]
pub struct VideoLayerCompositor {
    layers: BTreeMap<u64, VideoLayerEntry>,
    fullscreen_layer: Option<u64>,
    pacer: FramePacer,
}

impl VideoLayerCompositor {
    /// Creates an empty compositor configured for `target_fps` Hz.
    #[must_use]
    pub fn new(target_fps: u32) -> Self {
        Self {
            layers: BTreeMap::new(),
            fullscreen_layer: None,
            pacer: FramePacer::new(target_fps),
        }
    }

    /// Registers or updates the target viewport rectangle of `layer_id`.
    pub fn register_layer(&mut self, layer_id: u64, rect: VideoLayerRect) {
        if let Some(entry) = self.layers.get_mut(&layer_id) {
            entry.rect = rect;
        } else {
            self.layers
                .insert(layer_id, VideoLayerEntry { rect, frame: None });
        }
    }

    /// Unregisters `layer_id` and exits fullscreen if it held focus.
    pub fn remove_layer(&mut self, layer_id: u64) {
        self.layers.remove(&layer_id);
        if self.fullscreen_layer == Some(layer_id) {
            self.fullscreen_layer = None;
        }
    }

    /// Uploads a new RGBA frame into `layer_id` without invalidating DOM layout.
    pub fn upload_frame(&mut self, layer_id: u64, frame: UploadedVideoFrame) -> bool {
        let Some(entry) = self.layers.get_mut(&layer_id) else {
            return false;
        };
        entry.frame = Some(frame);
        true
    }

    /// Switches `layer_id` into viewport fullscreen letterboxing when registered.
    pub fn enter_fullscreen(&mut self, layer_id: u64) -> bool {
        if !self.layers.contains_key(&layer_id) {
            return false;
        }
        self.fullscreen_layer = Some(layer_id);
        true
    }

    /// Exits fullscreen back to inline layout composition.
    pub fn exit_fullscreen(&mut self) {
        self.fullscreen_layer = None;
    }

    /// Active fullscreen layer identifier, if any.
    #[must_use]
    pub const fn fullscreen_layer(&self) -> Option<u64> {
        self.fullscreen_layer
    }

    /// Whether any video layer is currently fullscreen.
    #[must_use]
    pub const fn is_fullscreen(&self) -> bool {
        self.fullscreen_layer.is_some()
    }

    /// Read-only access to the frame pacer.
    #[must_use]
    pub const fn pacer(&self) -> &FramePacer {
        &self.pacer
    }

    /// Mutable access to the frame pacer.
    pub fn pacer_mut(&mut self) -> &mut FramePacer {
        &mut self.pacer
    }

    /// Directly composites active video layer pixels onto `target` with zero DOM relayout.
    pub fn composite_onto(&self, target: &mut Pixmap) -> usize {
        if let Some(fs_id) = self.fullscreen_layer
            && let Some(entry) = self.layers.get(&fs_id)
            && let Some(frame) = &entry.frame
        {
            target.pixels.fill(Color::new(0, 0, 0, 255));
            let rect = VideoLayerRect::fit_aspect_contained(
                target.width,
                target.height,
                frame.width,
                frame.height,
            );
            blit_scaled(target, rect, frame);
            return 1;
        }
        let mut count = 0;
        for entry in self.layers.values() {
            if let Some(frame) = &entry.frame {
                blit_scaled(target, entry.rect, frame);
                count += 1;
            }
        }
        count
    }
}

fn blit_scaled(target: &mut Pixmap, rect: VideoLayerRect, frame: &UploadedVideoFrame) {
    if rect.width == 0 || rect.height == 0 || target.width == 0 || target.height == 0 {
        return;
    }
    let dst_x0 = rect.x.min(target.width);
    let dst_y0 = rect.y.min(target.height);
    let dst_x1 = rect.x.saturating_add(rect.width).min(target.width);
    let dst_y1 = rect.y.saturating_add(rect.height).min(target.height);
    let rw = u64::from(rect.width);
    let rh = u64::from(rect.height);
    let fw = u64::from(frame.width);
    let fh = u64::from(frame.height);
    let stride_dst = target.width as usize;

    for dy in dst_y0..dst_y1 {
        let sy = ((u64::from(dy - rect.y).saturating_mul(fh)) / rh).min(fh - 1) as usize;
        for dx in dst_x0..dst_x1 {
            let sx = ((u64::from(dx - rect.x).saturating_mul(fw)) / rw).min(fw - 1) as usize;
            let src_idx = (sy * frame.width as usize + sx) * 4;
            let dst_idx = (dy as usize) * stride_dst + (dx as usize);
            if let (Some(px), Some(dst)) = (
                frame.rgba.get(src_idx..src_idx + 4),
                target.pixels.get_mut(dst_idx),
            ) {
                *dst = blend_over(*dst, Color::new(px[0], px[1], px[2], px[3]));
            }
        }
    }
}

fn blend_over(dst: Color, src: Color) -> Color {
    if src.a == 255 {
        return src;
    }
    if src.a == 0 {
        return dst;
    }
    let a = u16::from(src.a);
    let inv = 255 - a;
    let r = ((u16::from(src.r) * a + u16::from(dst.r) * inv) / 255) as u8;
    let g = ((u16::from(src.g) * a + u16::from(dst.g) * inv) / 255) as u8;
    let b = ((u16::from(src.b) * a + u16::from(dst.b) * inv) / 255) as u8;
    let out_a = ((a * 255 + u16::from(dst.a) * inv) / 255) as u8;
    Color::new(r, g, b, out_a)
}
