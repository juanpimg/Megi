//! Viewport-first and full-page loading on [`WebView`].

use crate::{NavigationMark, NavigationTimeline, WebError, WebFrame, WebView};

impl WebView {
    /// Renders only the first viewport of `url` and records the full content height.
    ///
    /// This is the fast path a shell uses before it asks for the full-page raster: the user
    /// sees the document without waiting for a potentially 8192-px surface. Call
    /// [`Self::render_full_page`] afterwards when scrolling needs the rest.
    pub fn load_viewport(&mut self, url: &str) -> Result<&WebFrame, WebError> {
        let mut timeline = NavigationTimeline::start();
        timeline.mark(NavigationMark::Requested);
        let (frame, _) = self.render_with(url, None, Vec::new(), None, false)?;
        timeline.mark(NavigationMark::DocumentReady);
        timeline.mark(NavigationMark::FirstFrame);
        self.history.truncate(self.index + 1);
        self.history.push(url.to_owned());
        self.index = self.history.len() - 1;
        self.frame = Some(frame);
        self.timeline = Some(timeline);
        Ok(self.frame.as_ref().expect("frame just stored"))
    }

    /// Rasterizes the full document of the current frame, keeping its URL and history.
    pub fn render_full_page(&mut self) -> Result<&WebFrame, WebError> {
        let Some(url) = self.frame.as_ref().map(|frame| frame.url.clone()) else {
            return Err(WebError::Load("no document to complete".to_owned()));
        };
        let (frame, _) = self.render_with(&url, None, Vec::new(), None, true)?;
        self.frame = Some(frame);
        if let Some(timeline) = self.timeline.as_mut() {
            timeline.mark(NavigationMark::FullPageReady);
        }
        Ok(self.frame.as_ref().expect("frame just stored"))
    }
}
