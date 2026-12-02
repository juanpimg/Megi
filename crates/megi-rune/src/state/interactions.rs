//! Short press ripples and focus-ring fades, kept on the shell's frame clock.

use rune::Tx;

use super::State;

/// How long a press ripple lasts, in seconds (the plan's 200 ms plus a short settle).
pub const RIPPLE_SECONDS: f64 = 0.25;
/// How long the custom focus ring takes to fade in.
pub const FOCUS_FADE_SECONDS: f64 = 0.1;

impl State {
    /// Starts a ripple at the press point of the control `key`.
    pub fn start_ripple(&mut self, key: &'static str, tx: &mut Tx) {
        let (x, y) = tx
            .press_point()
            .map_or((15.0, 15.0), |point| (point.x, point.y));
        self.ripples.insert(key, (x, y, tx.clock()));
    }

    /// Advances the interaction clocks and drops the ones that finished.
    pub fn tick_interactions(&mut self, clock: f64) -> bool {
        self.clock = clock;
        let before = self.ripples.len() + self.focus_rings.len();
        self.ripples
            .retain(|_, (_, _, started)| clock - *started < RIPPLE_SECONDS);
        self.focus_rings
            .retain(|_, started| clock - *started < FOCUS_FADE_SECONDS);
        let after = self.ripples.len() + self.focus_rings.len();
        // Keep drawing while any interaction is alive, even though no handler changed state.
        before != after || after > 0
    }

    /// `(x, y, progress)` for the control's live ripple, with progress in `0..=1`.
    #[must_use]
    pub fn ripple(&self, key: &str) -> Option<(f32, f32, f32)> {
        let (x, y, started) = *self.ripples.get(key)?;
        let age = (self.clock - started).clamp(0.0, RIPPLE_SECONDS);
        Some((x, y, (age / RIPPLE_SECONDS) as f32))
    }

    /// Opacity of the control's focus ring while it fades in.
    #[must_use]
    pub fn focus_fade(&self, key: &str) -> Option<f32> {
        let started = *self.focus_rings.get(key)?;
        let age = (self.clock - started).clamp(0.0, FOCUS_FADE_SECONDS);
        Some((age / FOCUS_FADE_SECONDS) as f32)
    }
}
