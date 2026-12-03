//! On-demand vertical bands beyond the first full-page raster.
//!
//! The engine can rasterize the first 8192 px of a document directly. Taller pages
//! request bands from the worker as the reader approaches the loaded edge; this cache
//! owns those RGBA rows and answers "which row do I paint at document y?" for the
//! viewport slice.

use std::sync::Arc;

/// One rasterized band, top-relative to the document.
#[derive(Clone, Debug)]
pub struct Band {
    /// First document row covered by `rgba`.
    pub top: u32,
    /// Number of rows in `rgba`.
    pub height: u32,
    /// RGBA8 rows, `width * height * 4` bytes.
    pub rgba: Arc<Vec<u8>>,
}

/// Bands loaded for one tab plus the request currently in flight.
#[derive(Default)]
pub struct BandCache {
    bands: Vec<Band>,
    in_flight: Option<u32>,
}

impl BandCache {
    /// Drops every band (a new navigation owns a new document).
    pub fn clear(&mut self) {
        self.bands.clear();
        self.in_flight = None;
    }

    /// Records that `top` was requested so the shell does not enqueue it twice.
    pub fn begin(&mut self, top: u32) {
        self.in_flight = Some(top);
    }

    /// Clears a failed request so a later scroll can retry it.
    pub fn cancel(&mut self) {
        self.in_flight = None;
    }

    /// Loaded bands in document order.
    #[cfg(test)]
    pub fn iter(&self) -> impl Iterator<Item = &Band> {
        self.bands.iter()
    }

    /// Stores a finished band and clears the in-flight request.
    pub fn insert(&mut self, band: Band, content_width: u32) -> bool {
        let rows = content_width as usize * 4;
        if rows == 0
            || band.height == 0
            || band.rgba.len() != rows.saturating_mul(band.height as usize)
        {
            self.in_flight = None;
            return false;
        }
        self.bands.retain(|existing| existing.top != band.top);
        self.bands.push(band);
        self.bands.sort_by_key(|band| band.top);
        self.in_flight = None;
        true
    }

    /// Whether document row `y` is available from the initial raster or a band.
    pub fn loaded(&self, y: u32, base_rows: u32) -> bool {
        y < base_rows
            || self
                .bands
                .iter()
                .any(|band| y >= band.top && y < band.top.saturating_add(band.height))
    }

    /// One RGBA row at document `y`, from the initial raster or a band.
    pub fn row<'a>(
        &'a self,
        y: u32,
        width: u32,
        base: &'a [u8],
        base_rows: u32,
    ) -> Option<&'a [u8]> {
        let row_bytes = width as usize * 4;
        if row_bytes == 0 {
            return None;
        }
        if y < base_rows {
            let start = (y as usize).checked_mul(row_bytes)?;
            return base.get(start..start + row_bytes);
        }
        self.bands.iter().find_map(|band| {
            if y < band.top || y >= band.top.saturating_add(band.height) {
                return None;
            }
            let start = ((y - band.top) as usize).checked_mul(row_bytes)?;
            band.rgba.get(start..start + row_bytes)
        })
    }

    /// Next band the shell should request for the current scroll position.
    ///
    /// First fills a hole inside the visible range (a jump to the end requests the
    /// band around the destination), then prefetches the band after the visible
    /// bottom when the reader is within one screen of it.
    pub fn missing(
        &self,
        content_h: u32,
        base_rows: u32,
        viewport_h: u32,
        scroll_y: f32,
    ) -> Option<(u32, u32)> {
        if base_rows == 0 || content_h <= base_rows || self.in_flight.is_some() {
            return None;
        }
        let viewport = viewport_h.max(1);
        let top = scroll_y.round().max(0.0) as u32;
        let bottom = top.saturating_add(viewport).min(content_h);
        if let Some(first) = (top..bottom).find(|y| !self.loaded(*y, base_rows)) {
            let band_top = if first < base_rows {
                first
            } else {
                (first / viewport) * viewport
            };
            return Some((band_top, viewport.min(content_h.saturating_sub(band_top))));
        }
        let next = bottom.saturating_add(viewport - 1) / viewport * viewport;
        if next < content_h && !self.loaded(next, base_rows) {
            return Some((next, viewport.min(content_h.saturating_sub(next))));
        }
        None
    }
}

impl super::tabs::Tab {
    /// Rows held by the initial full-page raster (`full_rgba` may be shorter than
    /// `content_h` for pages past the 8192-px cap).
    pub(super) fn raster_rows(&self) -> u32 {
        let row_bytes = self.content_w as usize * 4;
        if row_bytes == 0 {
            return 0;
        }
        (self.full_rgba.len() / row_bytes) as u32
    }

    /// Next band the worker should render for the current scroll position.
    pub fn missing_band(&self) -> Option<(u32, u32)> {
        self.bands.missing(
            self.content_h,
            self.raster_rows(),
            self.viewport_h,
            self.scroll_y,
        )
    }

    /// Marks `top` as in flight so repeated scrolls do not enqueue it twice.
    pub fn begin_band(&mut self, top: u32) {
        self.bands.begin(top);
    }

    /// Stores a finished band and repaints the visible slice.
    pub fn insert_band(&mut self, band: Band) {
        if self.bands.insert(band, self.content_w) {
            self.refresh_slice();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn band(top: u32, height: u32, width: u32) -> Band {
        Band {
            top,
            height,
            rgba: Arc::new(vec![0; width as usize * height as usize * 4]),
        }
    }

    #[test]
    fn a_jump_requests_the_band_around_the_destination() {
        let mut cache = BandCache::default();
        assert_eq!(cache.missing(12_000, 8_192, 800, 0.0), None);
        assert_eq!(
            cache.missing(12_000, 8_192, 800, 9_000.0),
            Some((8_800, 800))
        );
        cache.begin(8_800);
        assert_eq!(cache.missing(12_000, 8_192, 800, 9_000.0), None);
        assert!(cache.insert(band(8_800, 800, 4), 4));
        assert!(cache.loaded(9_000, 8_192));
        assert_eq!(
            cache.missing(12_000, 8_192, 800, 9_000.0),
            Some((9_600, 800))
        );
    }

    #[test]
    fn the_base_raster_wins_and_band_rows_follow() {
        let mut cache = BandCache::default();
        let base = vec![1u8; 4 * 4 * 4];
        assert_eq!(cache.row(3, 4, &base, 4), Some(&base[48..64]));
        assert!(cache.row(4, 4, &base, 4).is_none());
        assert!(cache.insert(band(4, 2, 4), 4));
        let row = cache.row(5, 4, &base, 4).expect("band row");
        assert_eq!(row.len(), 16);
    }

    #[test]
    fn an_empty_band_does_not_clear_the_previous_one() {
        let mut cache = BandCache::default();
        assert!(cache.insert(band(4, 2, 4), 4));
        assert!(!cache.insert(band(4, 0, 4), 4));
        assert!(cache.loaded(5, 4));
    }
}
