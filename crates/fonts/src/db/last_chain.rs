//! One-entry fallback-chain cache shared by text measurements.

use std::sync::Arc;

use super::{Font, FontStyle};

/// Last resolved fallback chain, matched against the incoming family list without
/// allocating the lowercased `FallbackChainKey` on every text measurement.
pub(crate) struct LastFallbackChain {
    pub(crate) families: Vec<String>,
    pub(crate) weight: u16,
    pub(crate) style: FontStyle,
    pub(crate) chain: Arc<Vec<Font>>,
}
