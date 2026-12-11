//! Deterministic bundled-font constructors.

use super::*;

impl FontDatabase {
    /// Loads the deterministic bundled fonts first (preserving bundled DejaVu priority
    /// for Latin and CSS generic families), then loads installed system fonts so
    /// per-glyph fallback can render CJK, Arabic, Hebrew, and emoji scripts.
    pub fn new_with_bundled_and_system_fonts() -> Self {
        let mut db = Self::new_with_bundled_fonts();
        db.load_system_fonts();
        db
    }
}
