//! Desktop preferences the shell honours but the framework does not expose.
//!
//! Rune has no accessibility API, so the shell reads the animation preference itself and
//! maps it to the design tokens: `prefers-reduced-motion` becomes [`Spring::INSTANT`],
//! which the WCAG 2.3.3 guidance requires for non-essential motion.
//!
//! Order of precedence:
//! 1. `MEGI_REDUCED_MOTION=1|0` — explicit override, also used by the tests.
//! 2. `GTK_ANIMATIONS=0` — GTK's own switch, honoured by most GTK apps.
//! 3. `gsettings get org.gnome.desktop.interface enable-animations` — GNOME/KDE default.
//! 4. Animations on.

use std::process::Command;

use rune::Spring;

/// True when the desktop asks for reduced motion.
pub(crate) fn reduced_motion() -> bool {
    decide(
        std::env::var("MEGI_REDUCED_MOTION").ok().as_deref(),
        std::env::var("GTK_ANIMATIONS").ok().as_deref(),
        gnome_animations_enabled,
    )
}

/// The precedence rule, separated from the environment so it can be tested without
/// mutating process state (`std::env::set_var` is unsafe and this crate forbids unsafe).
fn decide(
    override_value: Option<&str>,
    gtk_animations: Option<&str>,
    gnome: impl FnOnce() -> bool,
) -> bool {
    if let Some(value) = override_value {
        return matches!(value.trim(), "1" | "true" | "yes" | "on");
    }
    if let Some(value) = gtk_animations
        && matches!(value.trim(), "0" | "false" | "no" | "off")
    {
        return true;
    }
    !gnome()
}

/// `gsettings` answer, or `true` (animated) when the schema or the binary is missing.
fn gnome_animations_enabled() -> bool {
    let Ok(output) = Command::new("gsettings")
        .args(["get", "org.gnome.desktop.interface", "enable-animations"])
        .output()
    else {
        return true;
    };
    if !output.status.success() {
        return true;
    }
    !matches!(
        String::from_utf8_lossy(&output.stdout).trim(),
        "false" | "0"
    )
}

/// The spring the chrome should animate with.
///
/// Cached: the probe spawns `gsettings`, so it must run once per process, not once per
/// element (the view asks for it while building every button).
pub(crate) fn motion() -> Spring {
    static MOTION: std::sync::OnceLock<Spring> = std::sync::OnceLock::new();
    *MOTION.get_or_init(|| {
        if reduced_motion() {
            crate::view::tokens::MOTION_INSTANT
        } else {
            crate::view::tokens::MOTION_SNAPPY
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_override_wins_over_everything_else() {
        assert!(decide(Some("1"), Some("1"), || true));
        assert!(!decide(Some("0"), Some("0"), || false));
        assert!(decide(Some(" on "), None, || false));
    }

    #[test]
    fn gtk_animations_off_means_reduced_motion() {
        assert!(decide(None, Some("0"), || true));
        assert!(!decide(None, Some("1"), || true));
    }

    #[test]
    fn gnome_setting_is_the_fallback() {
        assert!(decide(None, None, || false));
        assert!(!decide(None, None, || true));
    }
}
