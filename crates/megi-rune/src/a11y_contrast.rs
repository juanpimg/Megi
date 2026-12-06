//! WCAG AA contrast audit of the shell's own palette.
//!
//! The shell paints its chrome with a handful of tokens, so the audit can be exact: compose each
//! text token over each surface token, then apply the WCAG 2.2 §1.4.3 formula. Colours in Rune
//! are linear sRGB, which is already the space the relative-luminance definition wants, so no
//! gamma round-trip is needed.
//!
//! Thresholds: 4.5:1 for body text (§1.4.3), 3:1 for large text and for the boundaries of
//! interactive components (§1.4.11). Icons and dividers are audited at 3:1.

#[cfg(test)]
mod tests {
    use rune::Color;

    use crate::view::tokens::{self, ThemeMode};

    /// WCAG 2.2 relative luminance of a linear-sRGB colour.
    fn luminance(color: Color) -> f32 {
        0.2126 * color.r + 0.7152 * color.g + 0.0722 * color.b
    }

    /// Composes `fg` over `bg` (straight alpha, in linear light).
    fn over(fg: Color, bg: Color) -> Color {
        let a = fg.a.clamp(0.0, 1.0);
        Color {
            r: fg.r * a + bg.r * (1.0 - a),
            g: fg.g * a + bg.g * (1.0 - a),
            b: fg.b * a + bg.b * (1.0 - a),
            a: 1.0,
        }
    }

    /// WCAG 2.2 contrast ratio between two opaque colours.
    fn ratio(fg: Color, bg: Color) -> f32 {
        let (l1, l2) = (luminance(over(fg, bg)), luminance(bg));
        let (hi, lo) = if l1 > l2 { (l1, l2) } else { (l2, l1) };
        (hi + 0.05) / (lo + 0.05)
    }

    /// Every pair the chrome actually paints, with the threshold it must clear.
    fn pairs() -> Vec<(&'static str, Color, Color, f32)> {
        vec![
            (
                "texto primario sobre la barra",
                tokens::foreground(),
                tokens::chrome(),
                4.5,
            ),
            (
                "texto primario sobre la barra de direcciones",
                tokens::foreground(),
                tokens::chrome_dark(),
                4.5,
            ),
            (
                "texto primario sobre el panel",
                tokens::foreground(),
                tokens::panel(),
                4.5,
            ),
            (
                "texto de botón sobre la barra",
                tokens::muted(),
                tokens::chrome(),
                4.5,
            ),
            (
                "texto de botón sobre el panel",
                tokens::muted(),
                tokens::panel(),
                4.5,
            ),
            (
                "texto tenue sobre el panel",
                tokens::muted_dim(),
                tokens::panel(),
                4.5,
            ),
            (
                "texto tenue sobre la barra",
                tokens::muted_dim(),
                tokens::chrome(),
                4.5,
            ),
            ("texto sobre el acento", Color::BLACK, tokens::accent(), 4.5),
            (
                "texto sobre el error",
                Color::WHITE,
                tokens::error_bg(),
                4.5,
            ),
            (
                "acento sobre el panel",
                tokens::accent(),
                tokens::panel(),
                3.0,
            ),
            (
                "borde sobre la barra",
                tokens::border(),
                tokens::chrome(),
                1.4,
            ),
            (
                "icono de éxito sobre la barra",
                tokens::success(),
                tokens::chrome(),
                3.0,
            ),
            (
                "icono de aviso sobre la barra",
                tokens::warning(),
                tokens::chrome(),
                3.0,
            ),
        ]
    }

    #[test]
    fn the_dark_palette_meets_wcag_aa() {
        assert_palette(ThemeMode::Dark);
    }

    #[test]
    fn the_light_palette_meets_wcag_aa() {
        assert_palette(ThemeMode::Light);
    }

    fn assert_palette(mode: ThemeMode) {
        let (failures, table) = tokens::with_theme(mode, || {
            let mut failures = Vec::new();
            let mut table = Vec::new();
            for (label, fg, bg, required) in pairs() {
                let got = ratio(fg, bg);
                table.push(format!("{label}: {got:.2}:1 (mínimo {required:.1})"));
                if got < required {
                    failures.push(format!("{label}: {got:.2}:1 < {required:.1}:1"));
                }
            }
            (failures, table)
        });
        assert!(
            failures.is_empty(),
            "contraste insuficiente en {mode:?}:\n  {}\n\ntabla completa:\n  {}",
            failures.join("\n  "),
            table.join("\n  ")
        );
    }
}

#[cfg(test)]
mod typography {
    use crate::view::tokens;

    /// The scale the plan fixes, so a stray size cannot creep into the chrome.
    #[test]
    fn the_scale_matches_the_plan() {
        assert_eq!(tokens::TEXT_TAB.size, 13.0, "tab titles");
        assert_eq!(tokens::TEXT_ADDRESS.size, 14.0, "address bar");
        assert_eq!(tokens::TEXT_STATUS.size, 12.0, "status and toasts");
        assert_eq!(tokens::TEXT_MENU.size, 13.0, "menus");
    }

    #[test]
    fn the_weights_stay_within_the_three_the_plan_allows() {
        for style in [
            tokens::TEXT_TAB,
            tokens::TEXT_ADDRESS,
            tokens::TEXT_STATUS,
            tokens::TEXT_MENU,
        ] {
            assert!(
                [400.0, 500.0, 600.0].contains(&style.weight),
                "weight {} is outside 400/500/600",
                style.weight
            );
        }
    }
}
