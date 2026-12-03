//! Viewport-first and full-page loading on [`WebView`].

use megi_render::{MAX_VIEWPORT_DIMENSION, RenderOptions, ScriptingMode, Viewport, render_url};

use crate::{NavigationMark, NavigationTimeline, WebError, WebFrame, WebView, interact};

/// Which part of the document a render pass rasterizes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum RenderScope {
    /// The first viewport only (fast path).
    Viewport,
    /// The whole scrollable document, capped at [`MAX_VIEWPORT_DIMENSION`].
    FullPage,
    /// A vertical band of the full layout, for on-demand scrolling.
    Region { top: u32, height: u32 },
}

/// Probes the document and returns the full-height layout viewport.
pub(crate) fn target_viewport(
    url: &str,
    base_opts: &RenderOptions,
    width: u32,
    min_height: u32,
    form_post: &Option<(String, Vec<u8>)>,
) -> Result<Viewport, WebError> {
    let mut probe_opts = base_opts.clone();
    probe_opts.scripting = ScriptingMode::Disabled;
    probe_opts.encode_png = false;
    probe_opts.form_post = form_post.clone();
    let probe = render_url(url, &probe_opts).map_err(|error| WebError::Load(error.to_string()))?;
    let layout_h = interact::scrollable_content_height(&probe.layout)
        .max(probe.layout.dimensions.margin_box().height);
    let target_h = (layout_h.ceil() as u32)
        .max(min_height)
        .clamp(1, MAX_VIEWPORT_DIMENSION);
    Viewport::new(width, target_h).map_err(WebError::Render)
}

/// Applies the clamped band to `options`, returning the top actually rasterized.
pub(crate) fn apply_scope(
    scope: RenderScope,
    options: &mut RenderOptions,
    document_height: u32,
) -> u32 {
    match scope {
        RenderScope::Region { top, height } => apply_region(options, top, height, document_height),
        _ => 0,
    }
}

/// Applies the clamped band to `options`, returning the top actually rasterized.
pub(crate) fn apply_region(
    options: &mut RenderOptions,
    top: u32,
    height: u32,
    document_height: u32,
) -> u32 {
    let top = top.min(document_height.saturating_sub(1));
    let height = height
        .clamp(1, MAX_VIEWPORT_DIMENSION)
        .min(document_height - top)
        .max(1);
    options.scroll_y = top as f32;
    options.raster_height = Some(height);
    top
}

impl WebView {
    /// Renders only the first viewport of `url` and records the full content height.
    ///
    /// This is the fast path a shell uses before it asks for the full-page raster: the user
    /// sees the document without waiting for a potentially 8192-px surface. Call
    /// [`Self::render_full_page`] afterwards when scrolling needs the rest.
    pub fn load_viewport(&mut self, url: &str) -> Result<&WebFrame, WebError> {
        let mut timeline = NavigationTimeline::start();
        timeline.mark(NavigationMark::Requested);
        let (frame, _) = self.render_with(url, None, Vec::new(), None, RenderScope::Viewport)?;
        timeline.mark(NavigationMark::DocumentReady);
        timeline.mark(NavigationMark::FirstFrame);
        self.history.truncate(self.index + 1);
        self.history.push(url.to_owned());
        self.index = self.history.len() - 1;
        self.commit_frame(frame);
        self.timeline = Some(timeline);
        Ok(self.frame.as_ref().expect("frame just stored"))
    }

    /// Rasterizes the full document of the current frame, keeping its URL and history.
    pub fn render_full_page(&mut self) -> Result<&WebFrame, WebError> {
        let Some(url) = self.frame.as_ref().map(|frame| frame.url.clone()) else {
            return Err(WebError::Load("no document to complete".to_owned()));
        };
        let (frame, _) = self.render_with(&url, None, Vec::new(), None, RenderScope::FullPage)?;
        self.commit_frame(frame);
        if let Some(timeline) = self.timeline.as_mut() {
            timeline.mark(NavigationMark::FullPageReady);
        }
        Ok(self.frame.as_ref().expect("frame just stored"))
    }

    /// Rasterizes a vertical band of the current document, for on-demand scrolling.
    ///
    /// The band uses the same full-height layout as [`Self::render_full_page`], so its
    /// pixels match the corresponding rows of the full-page raster; only the band is
    /// painted and rasterized. `WebFrame::region_top` reports the clamped top.
    pub fn render_region(&mut self, top: u32, height: u32) -> Result<WebFrame, WebError> {
        let Some(url) = self.frame.as_ref().map(|frame| frame.url.clone()) else {
            return Err(WebError::Load(
                "no document to render a region of".to_owned(),
            ));
        };
        let (frame, _) = self.render_with(
            &url,
            None,
            Vec::new(),
            None,
            RenderScope::Region { top, height },
        )?;
        Ok(frame)
    }
}
