//! Empty-SVG-sprite detection for the image load stage (SVG 2 §7.2).

/// True for the `<svg width="0" height="0">` sprites sites inline as symbol banks.
///
/// SVG 2 §7.2: an outermost `svg` with a zero width or height establishes no viewport and
/// renders nothing, so it is not a broken image. Bootstrap Icons ships exactly this shape in
/// `data:image/svg+xml;base64,…` (erlang.org), and counting it as a failure both warned and
/// made `real_site_check` report the whole page as degraded.
pub(super) fn is_empty_sprite(bytes: &[u8]) -> bool {
    let head = String::from_utf8_lossy(&bytes[..bytes.len().min(512)]);
    let Some(start) = head.find("<svg") else {
        return false;
    };
    let root = &head[start..];
    let Some(end) = root.find('>') else {
        return false;
    };
    let tag = &root[..end];
    let declares_zero = |name: &str| {
        tag.find(name)
            .map(|at| &tag[at + name.len()..])
            .and_then(|rest| rest.trim_start().strip_prefix('='))
            .map(|rest| {
                rest.trim_start()
                    .trim_start_matches(['"', '\''])
                    .starts_with('0')
            })
            .unwrap_or(false)
    };
    // A symbol bank is `<svg width="0" height="0">` where every shape lives inside
    // `<symbol>` and is drawn through `<use>` (SVG 2 §7.2): the root paints nothing by
    // design. A root that is only zero along one axis still has a size to report, so it
    // stays a real (failing) render.
    declares_zero("width") && declares_zero("height")
}

#[cfg(test)]
mod empty_sprite_tests {
    use super::is_empty_sprite;

    #[test]
    fn a_symbol_bank_is_not_a_broken_image() {
        // The exact shape erlang.org inlines: a symbols-only sprite.
        let sprite = br##"<svg color="#202020" xmlns="http://www.w3.org/2000/svg" width="0" height="0"><symbol id="a"/></svg>"##;
        assert!(is_empty_sprite(sprite));
    }

    #[test]
    fn one_zero_axis_is_not_a_symbol_bank() {
        // `<svg width="0" height="24">` still has a size to report, so it stays a real
        // render rather than a silently skipped sprite.
        let skewed = br#"<svg width="0" height="24"><symbol id="a"/></svg>"#;
        assert!(!is_empty_sprite(skewed));
        let tall = br#"<svg width="24" height="0"><symbol id="a"/></svg>"#;
        assert!(!is_empty_sprite(tall));
    }

    #[test]
    fn a_zero_width_painted_svg_is_a_broken_image() {
        let corrupt = br#"<svg width="0" height="10"><rect width="10" height="10"/></svg>"#;
        assert!(!is_empty_sprite(corrupt));
    }

    #[test]
    fn a_painted_svg_is_a_real_image() {
        let logo = br#"<svg viewBox="0 0 1594 1397"><path d="M0 0"/></svg>"#;
        assert!(!is_empty_sprite(logo));
        let sized = br#"<svg width="60" height="52"><path d="M0 0"/></svg>"#;
        assert!(!is_empty_sprite(sized));
    }

    #[test]
    fn a_non_svg_payload_is_never_a_sprite() {
        assert!(!is_empty_sprite(b"\x89PNG\r\n\x1a\n"));
    }
}
