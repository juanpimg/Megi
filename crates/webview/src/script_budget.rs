//! Budget for scripts executed before the first paint.
//!
//! The full-page pass still runs every script allowed by the real-site profile; this cap only
//! moves oversized bundles and data blobs out of the critical path to the first viewport.

/// Largest single script executed before the first paint.
///
/// YouTube's `base.js` needs ~22 s of scripting in debug builds. Running it in the
/// viewport pass exceeds the shell's 20 s load watchdog even though the network and
/// layout finish in about one second. Deferring it to `render_full_page` keeps the
/// first frame honest and immediate; nothing is dropped permanently.
pub const VIEWPORT_MAX_SCRIPT_BYTES: usize = 800_000;
