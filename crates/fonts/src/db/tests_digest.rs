//! Identity-digest tests, split out to keep `tests.rs` inside the line budget.

#[cfg(test)]
mod identity_digest_tests {
    use crate::db::load::{
        IDENTITY_FULL_BYTES, IDENTITY_WINDOW_BYTES, IDENTITY_WINDOWS, identity_sample,
    };
    use crate::db::*;

    #[test]
    fn digest_changes_with_face_identity_not_just_count() {
        let mut a = FontDatabase::new();
        let mut b = FontDatabase::new();
        a.load_font_data(BUNDLED_FONTS[0].1.to_vec())
            .expect("regular");
        b.load_font_data(BUNDLED_FONTS[1].1.to_vec()).expect("bold");
        assert_eq!(a.order.len(), b.order.len(), "same number of faces");
        assert_ne!(
            a.identity_digest(),
            b.identity_digest(),
            "different faces with the same count must have different digests (#1218)"
        );
    }

    /// A host with ~1 200 system faces made `layout` spend 4 096,5 ms of a
    /// 4 114,7 ms stage hashing every byte of every face. The digest only has to
    /// identify *which* faces are loaded, so large faces contribute a bounded
    /// sample: length is mixed by the caller through the offsets, and the windows
    /// must still reach the first and the last byte.
    #[test]
    fn file_backed_faces_change_the_digest_without_reading_their_bytes() {
        // System faces are `Source::File`. The digest uses path + (len, mtime), so
        // replacing the file at the same path must change the cache key even though the
        // face metadata (family, PostScript name, weight) stays identical.
        let dir = std::env::temp_dir().join(format!("megi-font-identity-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("temp dir");
        let path = dir.join("face.ttf");
        std::fs::write(&path, BUNDLED_FONTS[0].1).expect("regular face");
        let mut db = FontDatabase::new();
        let ids = db.db.load_font_source(Source::File(path.clone()));
        assert_eq!(ids.len(), 1, "bundled face must register from disk");
        db.order.extend(ids);
        let before = db.identity_digest();

        std::fs::write(&path, BUNDLED_FONTS[1].1).expect("bold face");
        let after = db.identity_digest();
        assert_ne!(
            before, after,
            "the file-backed identity must follow len/mtime, not only face names"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn large_faces_contribute_a_bounded_spread_sample() {
        let mut offsets = Vec::new();

        assert_eq!(
            identity_sample(IDENTITY_FULL_BYTES, &mut offsets),
            IDENTITY_FULL_BYTES,
            "faces at the threshold are still hashed whole"
        );
        assert_eq!(offsets.first().copied(), Some(0));
        assert_eq!(offsets.last().copied(), Some(IDENTITY_FULL_BYTES - 1));

        let large = 8 * 1024 * 1024;
        let mixed = identity_sample(large, &mut offsets);
        assert_eq!(
            mixed,
            IDENTITY_WINDOWS * IDENTITY_WINDOW_BYTES,
            "an 8 MiB face must not cost O(bytes)"
        );
        assert_eq!(offsets.first().copied(), Some(0), "window starts at byte 0");
        assert_eq!(
            offsets.last().copied(),
            Some(large - 1),
            "last window ends on the final byte"
        );
        assert!(
            offsets.windows(2).all(|pair| pair[0] < pair[1]),
            "windows must be ordered and disjoint"
        );
        assert_eq!(
            offsets[IDENTITY_WINDOW_BYTES],
            (large - IDENTITY_WINDOW_BYTES) / (IDENTITY_WINDOWS - 1),
            "the second window starts one window-step in, so the spread is even"
        );
    }
}

#[cfg(test)]
mod fontconfig_substitution_tests {
    use crate::db::{FontDatabase, fontconfig_substitute};

    /// The map exists so a named family that is not installed resolves to the
    /// face fontconfig would hand Blink. Pin the metric-critical entries: a
    /// substitute with different advance widths silently changes the width of
    /// every legacy page (real-site parity treats >16/255 changed pixels as a
    /// mismatch, and `Times New Roman` is the Blink standard font).
    #[test]
    fn metrics_critical_families_match_fontconfig() {
        assert_eq!(
            fontconfig_substitute("times new roman"),
            Some("Liberation Serif"),
            "Times New Roman must use the metric-compatible Liberation Serif, not a \
             generic serif; Noto Serif is wider and inflates every legacy page"
        );
        assert_eq!(fontconfig_substitute("arial"), Some("Liberation Sans"));
        assert_eq!(
            fontconfig_substitute("helvetica"),
            Some("Nimbus Sans"),
            "fontconfig aliases Helvetica to the URW clone with matching advances"
        );
        assert_eq!(
            fontconfig_substitute("courier new"),
            Some("Liberation Mono")
        );
        assert_eq!(fontconfig_substitute("courier"), Some("Nimbus Mono PS"));
        assert_eq!(fontconfig_substitute("palatino"), Some("P052"));
        assert_eq!(fontconfig_substitute("consolas"), Some("DejaVu Sans Mono"));
    }

    /// Families that fontconfig sends to Noto Sans keep a single entry each so a
    /// typo cannot strand one of them on the last-resort face.
    #[test]
    fn noto_sans_aliases_are_covered() {
        for family in [
            "verdana",
            "tahoma",
            "trebuchet ms",
            "calibri",
            "segoe ui",
            "helvetica neue",
            "lucida console",
            "lucida sans",
            "impact",
            "monaco",
            "menlo",
            "arial black",
        ] {
            assert_eq!(
                fontconfig_substitute(family),
                Some("Noto Sans"),
                "{family} must resolve to the fontconfig default sans"
            );
        }
        assert_eq!(fontconfig_substitute("georgia"), Some("Noto Serif"));
        assert_eq!(fontconfig_substitute("comic sans ms"), Some("Z003"));
        assert_eq!(fontconfig_substitute("unknown family"), None);
    }

    /// A declared family that fontconfig substitutes must be tried after the
    /// literal name and before the generic fallbacks: `Times New Roman, serif`
    /// cannot skip Liberation Serif and land on DejaVu Serif.
    #[test]
    fn substitute_is_tried_before_the_generic_fallbacks() {
        let expanded = FontDatabase::expand_families(&["Times New Roman", "serif"]);
        let names: Vec<String> = expanded
            .iter()
            .filter_map(|family| match family {
                fontdb::Family::Name(name) => Some((*name).to_owned()),
                _ => None,
            })
            .collect();
        let literal = names
            .iter()
            .position(|name| name == "Times New Roman")
            .expect("the declared family stays in the list");
        let substitute = names
            .iter()
            .position(|name| name == "Liberation Serif")
            .expect("the fontconfig substitute is added");
        let generic = names
            .iter()
            .position(|name| name == "DejaVu Serif")
            .expect("the serif fallbacks are added");
        assert!(
            literal < substitute && substitute < generic,
            "order must be declared family, substitute, then generic fallbacks: {names:?}"
        );
    }
}
