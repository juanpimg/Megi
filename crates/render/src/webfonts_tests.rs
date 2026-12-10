#[cfg(test)]
mod supported_format_tests {
    use crate::webfonts_fetch::is_supported_format;

    #[test]
    fn woff1_is_a_supported_src_format() {
        // #1893: woff-only faces (postgresql.org) must reach the loader, not be discarded.
        assert!(is_supported_format("woff"));
        assert!(is_supported_format("WOFF"));
        assert!(is_supported_format("woff2"));
        assert!(is_supported_format("truetype"));
        assert!(!is_supported_format("unknown-format"));
    }

    #[test]
    fn docs_match_max_web_fonts_constant() {
        let webfonts_src = include_str!("webfonts.rs");
        let expected_line = format!(
            "//! - at most **{}** font faces attempted per render;",
            crate::webfonts::MAX_WEB_FONTS
        );
        assert!(
            webfonts_src.contains(&expected_line),
            "webfonts.rs doc comment must match MAX_WEB_FONTS={}",
            crate::webfonts::MAX_WEB_FONTS
        );
        let lib_src = include_str!("lib.rs");
        let expected_caps = format!("Caps: {} fonts,", crate::webfonts::MAX_WEB_FONTS);
        assert!(
            lib_src.contains(&expected_caps),
            "lib.rs doc comment must match MAX_WEB_FONTS={}",
            crate::webfonts::MAX_WEB_FONTS
        );
    }

    #[test]
    fn docs_match_the_web_font_byte_caps() {
        const MIB: usize = 1024 * 1024;
        let webfonts_src = include_str!("webfonts.rs");
        let per_source = format!(
            "//! - at most **{} MiB** per source (half the page budget);",
            crate::webfonts::MAX_WEB_FONT_BYTES / MIB
        );
        assert!(
            webfonts_src.contains(&per_source),
            "webfonts.rs doc comment must match MAX_WEB_FONT_BYTES={}",
            crate::webfonts::MAX_WEB_FONT_BYTES
        );
        let total = format!(
            "//! - at most **{} MiB** of accepted encoded bytes in total;",
            crate::webfonts::MAX_WEB_FONT_TOTAL_BYTES / MIB
        );
        assert!(
            webfonts_src.contains(&total),
            "webfonts.rs doc comment must match MAX_WEB_FONT_TOTAL_BYTES={}",
            crate::webfonts::MAX_WEB_FONT_TOTAL_BYTES
        );
        let lib_src = include_str!("lib.rs");
        let caps = format!(
            "{} MiB each,\n//!   {} MiB total;",
            crate::webfonts::MAX_WEB_FONT_BYTES / MIB,
            crate::webfonts::MAX_WEB_FONT_TOTAL_BYTES / MIB
        );
        assert!(
            lib_src.contains(&caps),
            "lib.rs doc comment must match the web-font byte caps ({caps})"
        );
    }
}

#[cfg(test)]
mod legacy_variations_tests {
    use crate::webfonts_fetch::face_sources;

    /// The `@font-face` captured verbatim from the stylesheet linked by <https://github.com/>
    /// (`https://github.githubassets.com/assets/marketing-ad382621f67ac457.css`).
    const GITHUB_MONA_SANS: &str = r#"@font-face{font-family:Mona Sans;src:url(MonaSansVF-wdth-wght-opsz-7a868ff47c93bd97.woff2)format("woff2 supports variations"),url(MonaSansVF-wdth-wght-opsz-7a868ff47c93bd97.woff2)format("woff2-variations");font-weight:200 900;font-display:swap;font-synthesis:none;font-feature-settings:"liga" 0}"#;

    fn sources(css: &str) -> Vec<String> {
        let sheet = megi_css::parse_stylesheet(css);
        face_sources(&sheet.font_faces[0])
            .into_iter()
            .map(str::to_string)
            .collect()
    }

    #[test]
    fn github_mona_sans_descriptor_reaches_the_loader() {
        // CSS Fonts 4 §4.3.1: format("woff2-variations") == format(woff2) tech(variations).
        assert_eq!(
            sources(GITHUB_MONA_SANS),
            vec!["MonaSansVF-wdth-wght-opsz-7a868ff47c93bd97.woff2"]
        );
    }

    #[test]
    fn non_standard_format_strings_stay_rejected() {
        // "woff2 supports variations" is absent from the §4.3.1 compatibility table, so it
        // is a parse error for that candidate; Chromium does the same (Blink's
        // `IsSupportedFontFormat` lists only the four `-variations` spellings).
        let quoted =
            r#"@font-face{font-family:F;src:url(f.woff2)format("woff2 supports variations")}"#;
        assert!(sources(quoted).is_empty());
        let quoted = r#"@font-face{font-family:F;src:url(f.woff2)format("zebra")}"#;
        assert!(sources(quoted).is_empty());
    }

    #[test]
    fn unquoted_format_keyword_selects_the_format() {
        // `<font-format>` also accepts bare keywords: `format(woff2)`, and an unknown
        // keyword is a parse error rather than "no hint" (§4.3.1).
        let css = "@font-face{font-family:F;src:url(f.woff2)format(woff2),url(g.otf)format(zebra)}";
        assert_eq!(sources(css), vec!["f.woff2"]);
    }
}

#[cfg(test)]
mod system_fonts_parity_tests {
    use crate::{RenderOptions, Viewport, render_url};

    #[test]
    fn system_fonts_mode_resolves_generic_sans_serif_like_chrome() {
        // CSS Fonts 4 §3.1: `sans-serif` is the platform default family, which Blink on
        // Linux sets to Arial (`sans_serif_font_family`) and fontconfig resolves to
        // Liberation Sans; `system-ui` follows the desktop's own choice (Noto Sans here).
        // Two different platform generics therefore select two different faces, exactly
        // as they do in Chrome.
        let page = |family: &str| {
            format!("data:text/html,<style>body{{font:32px {family}}}</style><p>Handgloves</p>")
        };
        let opts = RenderOptions {
            viewport: Viewport::new(420, 120).expect("viewport"),
            ..RenderOptions::default()
        };
        let system_opts = RenderOptions {
            system_fonts: true,
            ..opts
        };
        let generic = render_url(&page("sans-serif"), &system_opts).expect("system render");
        let named = render_url(&page("Arial"), &system_opts).expect("Arial render");
        let ui = render_url(&page("system-ui"), &system_opts).expect("system-ui render");
        assert!(!generic.png.is_empty() && !ui.png.is_empty(), "valid PNGs");
        // `sans-serif` is defined as the platform default family, so it must rasterize
        // exactly like that named family.
        assert_eq!(
            generic.png, named.png,
            "sans-serif must select the same face as the platform default family"
        );
        // And it must NOT be the desktop UI face: Blink's two platform generics differ.
        assert_ne!(
            generic.png, ui.png,
            "sans-serif and system-ui are distinct platform generics"
        );
    }
}
