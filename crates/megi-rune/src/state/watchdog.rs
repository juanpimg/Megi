//! Slow-page feedback: a load that takes too long stops showing the skeleton forever.

use super::State;

/// Seconds a navigation may stay loading before the shell reports it.
pub const SLOW_LOAD_SECONDS: f64 = 20.0;

impl State {
    /// Marks loads older than [`SLOW_LOAD_SECONDS`] as failed and returns whether anything changed.
    pub fn expire_slow_loads(&mut self, clock: f64) -> bool {
        let mut changed = false;
        for tab in &mut self.tabs {
            if !tab.loading {
                tab.loading_since = -1.0;
                continue;
            }
            if tab.loading_since < 0.0 {
                tab.loading_since = clock;
                continue;
            }
            if clock - tab.loading_since >= SLOW_LOAD_SECONDS {
                tab.loading = false;
                tab.loading_since = -1.0;
                tab.nav_error = Some(format!(
                    "La página tardó más de {SLOW_LOAD_SECONDS:.0} s en cargar; puedes reintentar"
                ));
                changed = true;
            }
        }
        changed
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_load_past_the_deadline_reports_an_error_and_stops_spinning() {
        let mut state = State::default();
        state.tab_mut().loading = true;
        assert!(
            !state.expire_slow_loads(1.0),
            "the first sample starts the clock"
        );
        assert!(state.tab().loading);
        assert!(state.expire_slow_loads(1.0 + SLOW_LOAD_SECONDS));
        assert!(!state.tab().loading);
        assert!(
            state
                .tab()
                .nav_error
                .as_deref()
                .is_some_and(|error| error.contains("tardó"))
        );
    }

    #[test]
    fn a_finished_load_is_left_alone() {
        let mut state = State::default();
        assert!(!state.expire_slow_loads(30.0));
        assert!(state.tab().nav_error.is_none());
    }
}
