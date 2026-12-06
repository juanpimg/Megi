//! Viewport-first and full-page loading on [`WebView`].

use megi_render::{
    MAX_VIEWPORT_DIMENSION, RenderOptions, ScriptingMode, Viewport, render_url_cached,
};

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

/// Reuses the committed frame's measured `content_height` when available, falling back
/// to [`target_viewport`] only when no viewport pass has measured the document yet.
pub(crate) fn resolve_target_viewport(
    frame: Option<&WebFrame>,
    url: &str,
    base_opts: &RenderOptions,
    width: u32,
    min_height: u32,
    form_post: &Option<(String, Vec<u8>)>,
) -> Result<Viewport, WebError> {
    if form_post.is_none()
        && let Some(committed) = frame
        && committed.url == url
        && committed.content_height > 0
    {
        let target_h = committed
            .content_height
            .max(min_height)
            .clamp(1, MAX_VIEWPORT_DIMENSION);
        return Viewport::new(width, target_h).map_err(WebError::Render);
    }
    target_viewport(url, base_opts, width, min_height, form_post)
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
    let mut cache = megi_render::RenderCache::new();
    let probe = render_url_cached(url, &probe_opts, &mut cache)
        .map_err(|error| WebError::Load(error.to_string()))?;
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
        self.stop_active_streams();
        self.script_cache.clear_for_navigation();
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
        let viewport_width = self.options.viewport.width;
        let already_covered = self.frame.as_ref().is_some_and(|frame| {
            frame.pixmap.width == viewport_width
                && (frame.full_page
                    || (frame.pixmap.height > 0 && frame.content_height <= frame.pixmap.height))
                // A viewport pass that deferred scripts (oversized bundles) has not
                // finished the document: the full pass is what runs them.
                && frame.stats.scripts_skipped == 0
        });
        if already_covered {
            if let Some(frame) = self.frame.as_mut() {
                frame.full_page = true;
            }
            if let Some(timeline) = self.timeline.as_mut() {
                timeline.mark(NavigationMark::FullPageReady);
            }
            return Ok(self.frame.as_ref().expect("frame just checked"));
        }
        let (frame, _) = self.render_with(&url, None, Vec::new(), None, RenderScope::FullPage)?;
        self.commit_full_page_frame(frame);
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
        if let Some(frame) = self.frame.as_ref()
            && let Some(cropped) = crop_full_frame(frame, top, height)
        {
            return Ok(cropped);
        }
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

    /// Navigates to the previous history entry.
    pub fn back(&mut self) -> Option<&WebFrame> {
        if !self.can_back() {
            return None;
        }
        let target = self.index - 1;
        let url = self.history[target].clone();
        self.stop_active_streams();
        let frame = self.render(&url).ok()?;
        self.index = target;
        self.commit_frame(frame);
        self.frame.as_ref()
    }

    /// Navigates to the next history entry.
    pub fn forward(&mut self) -> Option<&WebFrame> {
        if !self.can_forward() {
            return None;
        }
        let target = self.index + 1;
        let url = self.history[target].clone();
        self.stop_active_streams();
        let frame = self.render(&url).ok()?;
        self.index = target;
        self.commit_frame(frame);
        self.frame.as_ref()
    }

    /// Reloads the current history entry.
    pub fn reload(&mut self) -> Option<&WebFrame> {
        self.script_cache.clear_for_navigation();
        self.stop_active_streams();
        let url = self.history.get(self.index)?.clone();
        let frame = self.render(&url).ok()?;
        self.commit_frame(frame);
        self.frame.as_ref()
    }
}

/// Slices rows `[clamped_top .. clamped_top + clamped_h]` directly from a committed full-page raster.
fn crop_full_frame(frame: &WebFrame, top: u32, height: u32) -> Option<WebFrame> {
    if !frame.full_page || frame.pixmap.width == 0 || frame.pixmap.height == 0 {
        return None;
    }
    let doc_height = frame.content_height.max(frame.pixmap.height);
    let clamped_top = top.min(doc_height.saturating_sub(1));
    let clamped_h = height
        .clamp(1, MAX_VIEWPORT_DIMENSION)
        .min(doc_height - clamped_top)
        .max(1);
    if clamped_top.saturating_add(clamped_h) > frame.pixmap.height {
        return None;
    }
    let w = frame.pixmap.width;
    let start = (clamped_top as usize).checked_mul(w as usize)?;
    let len = (clamped_h as usize).checked_mul(w as usize)?;
    let end = start.checked_add(len)?;
    let src_slice = frame.pixmap.pixels.get(start..end)?;
    let mut pixmap = megi_raster::Pixmap::new(w, clamped_h);
    if pixmap.pixels.len() != len {
        return None;
    }
    pixmap.pixels.copy_from_slice(src_slice);
    Some(WebFrame {
        url: frame.url.clone(),
        pixmap,
        png: Vec::new(),
        hit_regions: Vec::new(),
        document: frame.document.clone(),
        content_height: frame.content_height,
        content_width: frame.content_width,
        full_page: false,
        region_top: clamped_top,
        video_tracks: Vec::new(),
        stats: frame.stats.clone(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::WebViewOptions;

    #[test]
    fn resolve_target_viewport_reuses_committed_content_height_without_probe() {
        let mut view =
            WebView::new(WebViewOptions::new(200, 120).expect("viewport")).expect("view");
        let html =
            "data:text/html,<body style='margin:0'><div style='height:900px'>hi</div></body>";
        view.load_viewport(html).expect("load_viewport");
        let opts = RenderOptions {
            no_network: true,
            ..RenderOptions::default()
        };
        let vp = view
            .with_frame(|frame| {
                resolve_target_viewport(Some(frame), html, &opts, 200, 120, &None).expect("vp")
            })
            .expect("committed frame");
        assert!(vp.height >= 900);
    }

    #[test]
    fn render_full_page_short_circuits_when_viewport_already_covers_content() {
        let mut view =
            WebView::new(WebViewOptions::new(200, 120).expect("viewport")).expect("view");
        let html = "data:text/html,<body style='margin:0'><div style='height:60px'>hi</div></body>";
        view.load_viewport(html).expect("load_viewport");
        assert!(!view.frame.as_ref().expect("frame").full_page);
        let before = view.cache.borrow().stats();

        let full = view.render_full_page().expect("render_full_page");
        assert!(full.full_page);
        let after = view.cache.borrow().stats();
        assert_eq!(after.layout_misses, before.layout_misses);
        assert_eq!(after.layout_hits, before.layout_hits);
    }

    #[test]
    fn repeated_render_reuses_css_and_layout_cache() {
        let mut view =
            WebView::new(WebViewOptions::new(200, 120).expect("viewport")).expect("view");
        let html = "data:text/html,<style>div{color:red}</style><div>hi</div>";
        view.load_viewport(html).expect("first load");
        view.load_viewport(html).expect("second load");
        let stats = view.cache.borrow().stats();
        assert!(stats.css_hits > 0, "expected css cache hit: {stats:?}");
        assert!(
            stats.layout_hits > 0,
            "expected layout cache hit: {stats:?}"
        );
    }
}
