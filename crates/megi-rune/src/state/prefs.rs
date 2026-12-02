use std::process::Command;

use rune::Spring;

pub(crate) fn reduced_motion() -> bool {
    decide(
        std::env::var("MEGI_REDUCED_MOTION").ok().as_deref(),
        std::env::var("GTK_ANIMATIONS").ok().as_deref(),
        gnome_animations_enabled,
    )
}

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
