//! Opening a second native window from `Ctrl+N`.
//!
//! Each window gets its own `State`, so it has its own tab strip, navigation history and
//! panels. History, bookmarks, downloads and settings are persisted to the same files, so a
//! restart or a new window sees what the others saved; there is no live cross-window sync.

use std::sync::atomic::{AtomicU64, Ordering};

use super::State;

impl State {
    /// Opens another shell window (desktop only), with its own tabs.
    pub fn open_new_window(&mut self) {
        #[cfg(not(test))]
        {
            let key = next_window_key();
            rune::open_window(rune::WindowSpec::new(key, crate::app_spec()));
        }
        #[cfg(test)]
        {
            self.windows_opened += 1;
        }
    }
}

/// A stable, unique key for each window Rune opens.
fn next_window_key() -> String {
    static NEXT: AtomicU64 = AtomicU64::new(2);
    format!("megi-window-{}", NEXT.fetch_add(1, Ordering::Relaxed))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn window_keys_are_unique_and_do_not_repeat_the_first() {
        let first = next_window_key();
        let second = next_window_key();
        assert_ne!(first, second);
        assert!(first.starts_with("megi-window-"));
        assert!(second.starts_with("megi-window-"));
    }

    #[test]
    fn ctrl_n_counts_one_window_request() {
        let mut state = State::default();
        state.open_new_window();
        assert_eq!(state.windows_opened, 1);
    }
}
