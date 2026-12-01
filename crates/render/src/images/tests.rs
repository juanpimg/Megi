//! Unit tests for the `<img>` loading stage.

use super::*;
use megi_net::{FetchOptions, ResourceLoader};

#[cfg(test)]
#[cfg(test)]
mod cap_tests {
    use super::*;

    #[test]
    fn configurable_max_images_replaces_the_hardcoded_collection_cap() {
        // `RenderOptions::max_images` is the configurable budget: refs beyond it
        // must be counted as capped, never silently dropped by a separate literal.
        const COUNT: usize = 1100;
        const PNG: &str = "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAQAAAAECAYAAACp8Z5+AAAAGUlEQVR42mP4z8DwH4SRIJoAlA8kIBhDAABiGiPd9wZR1QAAAABJRU5ErkJggg==";
        let mut html = String::from("<body>");
        for _ in 0..COUNT {
            html.push_str("<img src=\"");
            html.push_str(PNG);
            html.push_str("\">");
        }
        html.push_str("</body>");
        let document = megi_html::parse_document(&html, false);
        let base = megi_net::Url::parse("file:///tmp/page.html").expect("base URL");
        let mut loader = ResourceLoader::with_options(FetchOptions::default());
        let limits = ImageLimits {
            max_images: 1200,
            ..ImageLimits::default()
        };
        let mut warnings = Vec::new();
        let loaded = load_images(&document, &base, &mut loader, false, limits, &mut warnings);
        assert_eq!(loaded.loaded, COUNT, "all images fit the configured budget");
        assert_eq!(loaded.capped, 0, "no reference was silently discarded");
    }
}

#[cfg(test)]
mod default_cap_tests {
    use super::*;

    /// #2250: dense real pages (github 86 images, clarin 171) exceed the old 64 cap.
    #[test]
    fn default_image_cap_covers_dense_pages_without_dropping_references() {
        assert!(DEFAULT_MAX_IMAGES >= 256, "cap={DEFAULT_MAX_IMAGES}");
        assert!(crate::inline_svg::DEFAULT_MAX_INLINE_SVGS > 0);
        const COUNT: usize = 200;
        const PNG: &str = "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAQAAAAECAYAAACp8Z5+AAAAGUlEQVR42mP4z8DwH4SRIJoAlA8kIBhDAABiGiPd9wZR1QAAAABJRU5ErkJggg==";
        let mut html = String::from("<body>");
        for _ in 0..COUNT {
            html.push_str("<img src=\"");
            html.push_str(PNG);
            html.push_str("\">");
        }
        html.push_str("</body>");
        let document = megi_html::parse_document(&html, false);
        let base = megi_net::Url::parse("file:///tmp/page.html").expect("base URL");
        let mut loader = ResourceLoader::with_options(FetchOptions::default());
        let mut warnings = Vec::new();
        let loaded = load_images(
            &document,
            &base,
            &mut loader,
            false,
            ImageLimits::default(),
            &mut warnings,
        );
        assert_eq!(
            loaded.capped, 0,
            "no real <img> ref may be capped: {warnings:?}"
        );
        assert_eq!(
            loaded.loaded, COUNT,
            "all 200 images fit the default budget"
        );
    }
}

#[cfg(test)]
mod dedup_tests {
    use super::*;

    #[test]
    fn image_byte_cap_is_applied_during_fetch() {
        // A data URL larger than max_image_bytes must be rejected by the fetch layer
        // (response cap), not only by the post-load size check (#1213).
        let payload = "x".repeat(4096);
        let source = format!("<body><img src='data:image/png;base64,{payload}'></body>");
        let document = megi_html::parse_document(&source, false);
        let base = megi_net::Url::parse("file:///tmp/page.html").expect("base URL");
        let mut loader = ResourceLoader::with_options(FetchOptions::default());
        let limits = ImageLimits {
            max_image_bytes: 128,
            ..ImageLimits::default()
        };
        let mut warnings = Vec::new();
        let loaded = load_images(&document, &base, &mut loader, false, limits, &mut warnings);
        assert!(
            loaded.failed >= 1,
            "oversized image must fail: {warnings:?}"
        );
        assert!(
            warnings.iter().any(|w| w.contains("too large")),
            "the fetch-layer response cap must reject it: {warnings:?}"
        );
    }

    #[test]
    fn byte_identical_images_share_one_decode_across_urls() {
        // WHATWG HTML §4.8.4: the selected image URL is per element, but the decoded
        // bitmap is an implementation detail. Two URLs carrying identical bytes (e.g.
        // cache-busted CDN variants) must not pay for a second decode (#M9-IMAGE).
        let fixture = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../tests/fixtures/render/layout_aspect_ratio.png");
        let bytes = std::fs::read(fixture.canonicalize().expect("image fixture")).expect("read");
        let encoded = megi_net::base64_encode(&bytes);
        let source = format!(
            "<body><img src='data:image/png;base64,{encoded}#one'><img src='data:image/png;base64,{encoded}#two'></body>"
        );
        let document = megi_html::parse_document(&source, false);
        let base = megi_net::Url::parse("file:///tmp/page.html").expect("base URL");
        let mut loader = ResourceLoader::with_options(FetchOptions::default());
        let loaded = load_images(
            &document,
            &base,
            &mut loader,
            false,
            ImageLimits::default(),
            &mut Vec::new(),
        );
        assert_eq!(loaded.loaded, 2, "both <img> elements resolve");
        assert_eq!(
            loaded.downloaded_bytes,
            bytes.len(),
            "identical bytes must be downloaded once"
        );
        let bitmaps: Vec<_> = loaded.store.values().collect();
        let (w, h) = bitmaps[0].dimensions();
        assert_eq!(
            loaded.decoded_pixels,
            u64::from(w) * u64::from(h),
            "identical bytes must be decoded once"
        );
        assert!(std::sync::Arc::ptr_eq(bitmaps[0], bitmaps[1]));
    }

    #[test]
    fn zero_area_spacer_is_not_fetched() {
        // A zero-width `<img>` without `alt` can neither paint pixels nor expose text.
        // HN's indentation spacer (`<img src="s.gif" width="0" height="10">`) made the
        // image stage open an extra same-origin connection (~700 ms handshake, HN).
        let fixture = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../tests/fixtures/render/layout_aspect_ratio.png");
        let fixture = fixture.canonicalize().expect("fixture");
        let bytes = std::fs::read(&fixture).expect("read");
        let encoded = megi_net::base64_encode(&bytes);
        let source = format!(
            "<body><img src='data:image/png;base64,{encoded}' width='0' height='10'><img src='data:image/png;base64,{encoded}'></body>"
        );
        let document = megi_html::parse_document(&source, false);
        let base = megi_net::Url::parse("file:///tmp/page.html").expect("base URL");
        let mut loader = ResourceLoader::with_options(FetchOptions::default());
        let loaded = load_images(
            &document,
            &base,
            &mut loader,
            false,
            ImageLimits::default(),
            &mut Vec::new(),
        );
        assert_eq!(
            loaded.loaded, 1,
            "the zero-width spacer must not be fetched; only the visible image loads"
        );
        assert_eq!(
            loaded.downloaded_bytes,
            bytes.len(),
            "only one image body is downloaded"
        );
    }

    #[test]
    fn identical_image_urls_share_one_decode() {
        let fixture = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../tests/fixtures/render/layout_aspect_ratio.png");
        let fixture = fixture.canonicalize().expect("image fixture");
        let directory = fixture.parent().expect("fixture dir");
        let source = format!(
            "<body><img src='{}'><img src='{}'></body>",
            fixture.display(),
            fixture.display()
        );
        let document = megi_html::parse_document(&source, false);
        let base = megi_net::Url::parse(&format!("file://{}/page.html", directory.display()))
            .expect("base URL");
        let mut loader = ResourceLoader::with_options(FetchOptions::default());
        let loaded = load_images(
            &document,
            &base,
            &mut loader,
            false,
            ImageLimits::default(),
            &mut Vec::new(),
        );
        assert_eq!(loaded.loaded, 2, "both <img> elements resolve");
        assert_eq!(
            loaded.downloaded_bytes,
            std::fs::metadata(&fixture).expect("metadata").len() as usize,
            "the image is downloaded once"
        );
        let bitmaps: Vec<_> = loaded.store.values().collect();
        assert_eq!(bitmaps.len(), 2);
        assert!(
            std::sync::Arc::ptr_eq(bitmaps[0], bitmaps[1]),
            "the decoded bitmap is shared"
        );
    }
}
