//! What the desktop says about its colour scheme.
//!
//! Probed once per process: the shell must not spawn a helper while painting.

use std::sync::OnceLock;

/// Returns `true` when the desktop asks applications for a dark palette.
///
/// Order matters: the freedesktop setting wins, then the GTK theme name (which carries
/// the variant in its suffix), and light is the fallback so an unknown desktop stays on
/// the reference design rather than flipping unexpectedly.
pub fn system_prefers_dark() -> bool {
    static CACHED: OnceLock<bool> = OnceLock::new();
    *CACHED.get_or_init(probe)
}

fn probe() -> bool {
    if let Ok(output) = std::process::Command::new("gsettings")
        .args(["get", "org.gnome.desktop.interface", "color-scheme"])
        .output()
        && output.status.success()
    {
        let value = String::from_utf8_lossy(&output.stdout).to_ascii_lowercase();
        if value.contains("prefer-dark") {
            return true;
        }
        if value.contains("prefer-light") || value.contains("default") {
            return false;
        }
    }
    match std::env::var("GTK_THEME") {
        Ok(theme) => theme.to_ascii_lowercase().contains("dark"),
        Err(_) => false,
    }
}
