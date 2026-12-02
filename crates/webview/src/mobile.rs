//! Mobile platform adapter over [`crate::WebView`] for Android & iOS (M10#5).
//!
//! Translates physical-pixel touch gestures using device pixel ratio, safe-area insets,
//! soft-keyboard commits, and app lifecycle signals (`Background`/`LowMemory`/`Foreground`)
//! onto the shared platform-agnostic [`WebView`] engine without windowing dependencies.

use megi_render::Viewport;

use crate::{ClickOutcome, WebError, WebEvent, WebView, WebViewOptions};

const TAP_DRAG_THRESHOLD_CSS: f32 = 6.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MobilePlatform {
    Android,
    Ios,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct SafeAreaInsets {
    pub top_css: f32,
    pub right_css: f32,
    pub bottom_css: f32,
    pub left_css: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MobileViewport {
    width_px: u32,
    height_px: u32,
    device_pixel_ratio: f32,
    safe_area: SafeAreaInsets,
}

impl MobileViewport {
    pub fn new(
        width_px: u32,
        height_px: u32,
        device_pixel_ratio: f32,
        safe_area: SafeAreaInsets,
    ) -> Result<Self, WebError> {
        if !device_pixel_ratio.is_finite() || device_pixel_ratio <= 0.0 {
            return Err(WebError::Load(
                "device_pixel_ratio must be positive".to_owned(),
            ));
        }
        let css_w = ((width_px as f32) / device_pixel_ratio).round().max(1.0) as u32;
        let css_h = ((height_px as f32) / device_pixel_ratio).round().max(1.0) as u32;
        let _ = Viewport::new(css_w, css_h).map_err(WebError::Render)?;
        Ok(Self {
            width_px,
            height_px,
            device_pixel_ratio,
            safe_area,
        })
    }

    #[must_use]
    pub fn css_width(&self) -> u32 {
        ((self.width_px as f32) / self.device_pixel_ratio)
            .round()
            .max(1.0) as u32
    }

    #[must_use]
    pub fn css_height(&self) -> u32 {
        ((self.height_px as f32) / self.device_pixel_ratio)
            .round()
            .max(1.0) as u32
    }

    #[must_use]
    pub fn device_pixel_ratio(&self) -> f32 {
        self.device_pixel_ratio
    }

    #[must_use]
    pub fn safe_area(&self) -> SafeAreaInsets {
        self.safe_area
    }

    #[must_use]
    pub fn px_to_css(&self, x_px: f32, y_px: f32) -> (f32, f32) {
        (
            x_px / self.device_pixel_ratio,
            y_px / self.device_pixel_ratio,
        )
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TouchPhase {
    Begin,
    Move,
    End,
    Cancel,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TouchEvent {
    pub pointer_id: u32,
    pub phase: TouchPhase,
    pub x_px: f32,
    pub y_px: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MobileLifecycle {
    Foreground,
    Background,
    LowMemory,
    Terminating,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TouchOutcome {
    Consumed,
    ScrollChanged(i32),
    Click(ClickOutcome),
}

struct ActivePointer {
    id: u32,
    last_x_css: f32,
    last_y_css: f32,
    dragged: bool,
}

/// Mobile-oriented wrapper sharing [`WebView`] across Android (JNI) and iOS (Swift/FFI).
pub struct MobileWebView {
    platform: MobilePlatform,
    viewport: MobileViewport,
    view: WebView,
    scroll_y_css: f32,
    paused: bool,
    active_pointer: Option<ActivePointer>,
}

impl MobileWebView {
    pub fn new(platform: MobilePlatform, viewport: MobileViewport) -> Result<Self, WebError> {
        let mut opts = WebViewOptions::new(viewport.css_width(), viewport.css_height())?;
        opts.full_page = true;
        let view = WebView::new(opts)?;
        Ok(Self {
            platform,
            viewport,
            view,
            scroll_y_css: 0.0,
            paused: false,
            active_pointer: None,
        })
    }

    #[must_use]
    pub fn platform(&self) -> MobilePlatform {
        self.platform
    }

    #[must_use]
    pub fn scroll_y(&self) -> f32 {
        self.scroll_y_css
    }

    #[must_use]
    pub fn is_paused(&self) -> bool {
        self.paused
    }

    #[must_use]
    pub fn current_url(&self) -> Option<&str> {
        self.view.current_url()
    }

    pub fn load(&mut self, url: &str) -> Result<(), WebError> {
        self.scroll_y_css = 0.0;
        self.active_pointer = None;
        let _ = self.view.load(url)?;
        Ok(())
    }

    pub fn on_touch(&mut self, ev: TouchEvent) -> Result<TouchOutcome, WebError> {
        let (x_css, y_css) = self.viewport.px_to_css(ev.x_px, ev.y_px);
        match ev.phase {
            TouchPhase::Begin => {
                self.active_pointer = Some(ActivePointer {
                    id: ev.pointer_id,
                    last_x_css: x_css,
                    last_y_css: y_css,
                    dragged: false,
                });
                self.view.enqueue_event(WebEvent::PointerDown {
                    x: x_css,
                    y: y_css + self.scroll_y_css,
                });
                Ok(TouchOutcome::Consumed)
            }
            TouchPhase::Move => {
                let Some(ptr) = self.active_pointer.as_mut() else {
                    return Ok(TouchOutcome::Consumed);
                };
                if ptr.id != ev.pointer_id {
                    return Ok(TouchOutcome::Consumed);
                }
                let dx = x_css - ptr.last_x_css;
                let dy = y_css - ptr.last_y_css;
                ptr.last_x_css = x_css;
                ptr.last_y_css = y_css;
                if dx.hypot(dy) >= TAP_DRAG_THRESHOLD_CSS || ptr.dragged {
                    ptr.dragged = true;
                    self.scroll_y_css = (self.scroll_y_css - dy).max(0.0);
                    return Ok(TouchOutcome::ScrollChanged(self.scroll_y_css.round() as i32));
                }
                Ok(TouchOutcome::Consumed)
            }
            TouchPhase::End => {
                let Some(ptr) = self.active_pointer.take() else {
                    return Ok(TouchOutcome::Consumed);
                };
                if ptr.dragged {
                    return Ok(TouchOutcome::Consumed);
                }
                let doc_y = y_css + self.scroll_y_css;
                let outcome = match self.view.click_at(x_css, doc_y)? {
                    ClickOutcome::NavigateLink(next_url) => {
                        self.load(&next_url)?;
                        ClickOutcome::Navigated(next_url)
                    }
                    other => other,
                };
                Ok(TouchOutcome::Click(outcome))
            }
            TouchPhase::Cancel => {
                self.active_pointer = None;
                Ok(TouchOutcome::Consumed)
            }
        }
    }

    pub fn commit_text(&mut self, text: &str) -> Result<bool, WebError> {
        self.view.type_text(text)
    }

    pub fn on_lifecycle(&mut self, event: MobileLifecycle) {
        match event {
            MobileLifecycle::Foreground => self.paused = false,
            MobileLifecycle::Background | MobileLifecycle::Terminating => self.paused = true,
            MobileLifecycle::LowMemory => {
                let _ = self.view.drain_events();
            }
        }
    }

    #[must_use]
    pub fn frame_rgba8(&self) -> Option<(u32, u32, Vec<u8>)> {
        self.view.with_frame(|f| {
            let mut rgba = Vec::with_capacity(f.pixmap.pixels.len() * 4);
            for c in &f.pixmap.pixels {
                rgba.push(c.r);
                rgba.push(c.g);
                rgba.push(c.b);
                rgba.push(c.a);
            }
            (f.pixmap.width, f.pixmap.height, rgba)
        })
    }
}
