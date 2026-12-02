//! Toast banner lifetime: showing a message and expiring it on the clock.

use super::State;

impl State {
    pub fn show_toast(&mut self, message: &str, now: f64, seconds: f64) {
        self.toast = Some((message.to_owned(), now + seconds));
    }

    pub fn expire_toast(&mut self, now: f64) -> bool {
        if self.toast.as_ref().is_some_and(|(_, until)| now >= *until) {
            self.toast = None;
            return true;
        }
        false
    }
}
