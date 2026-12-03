//! Cloneable handle used by shell callbacks to enqueue renders on the worker.

use std::collections::HashMap;
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex};

use super::worker::{NavRequest, NavTarget};

/// Cloneable handle used by UI callbacks to enqueue async renders on the worker.
#[derive(Clone)]
pub struct NavSender {
    pub(crate) tx: Arc<Mutex<Sender<NavRequest>>>,
    pub(crate) generations: Arc<Mutex<HashMap<u64, u64>>>,
    /// Newest generation queued per tab; the worker uses it to skip obsolete full-page work.
    pub(crate) latest: Arc<Mutex<HashMap<u64, u64>>>,
}

impl NavSender {
    fn send(&self, tab_id: u64, target: NavTarget) {
        let generation = {
            let mut map = self.generations.lock().expect("generation mutex poisoned");
            let counter = map.entry(tab_id).or_insert(0);
            // Only a navigation supersedes what came before it; a click, a keystroke or
            // a resize must not invalidate the document a navigation is about to deliver.
            if target.supersedes() {
                *counter += 1;
            }
            *counter
        };
        self.latest
            .lock()
            .expect("latest mutex poisoned")
            .insert(tab_id, generation);
        if let Ok(tx) = self.tx.lock() {
            let _ = tx.send(NavRequest {
                tab_id,
                target,
                generation,
            });
        }
    }

    /// Newest generation already enqueued for `tab_id`; results older than it are stale.
    pub fn current(&self, tab_id: u64) -> u64 {
        self.generations
            .lock()
            .expect("generation mutex poisoned")
            .get(&tab_id)
            .copied()
            .unwrap_or(0)
    }
    pub fn request(&self, tab_id: u64, url: &str) {
        self.send(tab_id, NavTarget::Url(url.to_owned()));
    }
    pub fn back(&self, tab_id: u64) {
        self.send(tab_id, NavTarget::Back);
    }
    pub fn forward(&self, tab_id: u64) {
        self.send(tab_id, NavTarget::Forward);
    }
    pub fn reload(&self, tab_id: u64) {
        self.send(tab_id, NavTarget::Reload);
    }
    pub fn region(&self, tab_id: u64, top: u32, height: u32) {
        self.send(tab_id, NavTarget::Region { top, height });
    }
    pub fn resize(&self, tab_id: u64, width: u32, height: u32) {
        self.send(tab_id, NavTarget::Resize(width, height));
    }
    /// Asks the worker to search the committed document of `tab_id`.
    /// Fetches `href` for the shell to save.
    pub fn download(&self, tab_id: u64, href: String) {
        self.send(tab_id, NavTarget::Download(href));
    }

    pub fn find(&self, tab_id: u64, query: &str, whole_word: bool) {
        self.send(tab_id, NavTarget::Find(query.to_owned(), whole_word));
    }
    pub fn click(&self, tab_id: u64, x: f32, y: f32) {
        self.send(tab_id, NavTarget::Click { x, y });
    }
    pub fn type_text(&self, tab_id: u64, text: &str) {
        self.send(tab_id, NavTarget::TypeText(text.to_owned()));
    }
    pub fn key_down(&self, tab_id: u64, key: &str, code: &str, mods: rune::Mods) {
        self.send(
            tab_id,
            NavTarget::KeyDown {
                key: key.to_owned(),
                code: code.to_owned(),
                ctrl: mods.ctrl,
                shift: mods.shift,
                alt: mods.alt,
                meta: mods.cmd,
            },
        );
    }
    pub fn close(&self, tab_id: u64) {
        if let Ok(tx) = self.tx.lock() {
            let _ = tx.send(NavRequest {
                tab_id,
                target: NavTarget::Close,
                generation: 0,
            });
        }
    }
}
