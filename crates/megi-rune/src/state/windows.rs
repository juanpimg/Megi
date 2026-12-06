//! Opening a second native window from `Ctrl+N`.
//!
//! Each window gets its own `State`, so it has its own tab strip, navigation history and
//! panels. History, bookmarks, downloads and settings are persisted to the same files, so a
//! restart or a new window sees what the others saved; there is no live cross-window sync.

use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};

use super::State;

/// URL a window that is about to start should open first. The event loop calls the new
/// window's `init` after the handler that requested it returns, so one slot is enough.
static PENDING_URL: Mutex<Option<String>> = Mutex::new(None);

/// Initial state for the main window and for every window `Ctrl+N` or a tab drag opens.
pub(crate) fn init_state() -> State {
    let mut state = State::default();
    if let Some(url) = PENDING_URL
        .lock()
        .unwrap_or_else(|poison| poison.into_inner())
        .take()
    {
        state.navigate(&url);
    }
    state
}

impl State {
    /// Opens another shell window (desktop only), with its own tabs.
    pub fn open_new_window(&mut self) {
        self.open_new_window_with_url(None);
    }

    /// Opens another window and asks it to load `url` first, as dragging a tab out does.
    pub fn open_new_window_with_url(&mut self, url: Option<String>) {
        #[cfg(not(test))]
        {
            *PENDING_URL
                .lock()
                .unwrap_or_else(|poison| poison.into_inner()) = url.clone();
            let key = next_window_key();
            rune::open_window(rune::WindowSpec::new(key, crate::app_spec()));
        }
        #[cfg(test)]
        {
            self.windows_opened += 1;
            if let Some(url) = url {
                self.window_urls.push(url);
            }
        }
        #[cfg(not(test))]
        let _ = url;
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

    #[test]
    fn a_dragged_url_reaches_the_new_window_request() {
        let mut state = State::default();
        state.open_new_window_with_url(Some("https://example.com/out".to_owned()));
        assert_eq!(state.window_urls, ["https://example.com/out"]);
    }

    #[test]
    fn the_app_menu_is_clamped_with_its_own_height() {
        let mut state = State {
            viewport_w: 1280.0,
            viewport_h: 768.0,
            ..State::default()
        };
        // Open near the bottom-right corner: the whole 15-row menu must stay on screen.
        state.open_app_menu(1270.0, 760.0);
        let (x, y) = state.app_menu.expect("menu opened");
        assert!(
            x + crate::state::CONTEXT_MENU_W <= 1280.0,
            "menu stays inside horizontally"
        );
        assert!(
            y + crate::state::MENU_APP_H <= 768.0,
            "menu stays inside vertically: y={y} + h={} > 768",
            crate::state::MENU_APP_H
        );
    }
}
