//! megi-rune — minimal Rune UI shell over the Megi web engine.
//!
//! Run with a display:   cargo run -p megi-rune
//! Headless snapshot:    cargo run -p megi-rune -- --snap shell.png
//! Dump element tree:    cargo run -p megi-rune -- --tree

#![forbid(unsafe_code)]

mod a11y_audit;
mod a11y_contrast;
mod state;
mod view;

use rune::AppSpec;
use state::State;

/// Deterministic scene: renders a small inline page through the real engine,
/// useful for verifying the frame-to-pixels path without the network.
fn inline_page(s: &mut State) {
    s.navigate_blocking("data:text/html,<h1 style='font:48px sans-serif'>Puente OK</h1>");
}

/// Golden scene: Hacker News rendered through the real network stack.
fn hacker_news(s: &mut State) {
    s.navigate_blocking("https://news.ycombinator.com/");
}

/// Golden scene: the Rust home page.
fn rust_lang(s: &mut State) {
    s.navigate_blocking("https://www.rust-lang.org/");
}

/// Golden scene: a Wikipedia article.
fn wikipedia(s: &mut State) {
    s.navigate_blocking("https://es.wikipedia.org/wiki/Historia_de_España");
}

/// Deterministic scene: opens the link context menu at a fixed spot so the
/// overlay can be snapshotted and reviewed visually.
fn context_menu_scene(s: &mut State) {
    s.open_context_menu(
        "https://es.wikipedia.org/wiki/Historia_de_España",
        320.0,
        260.0,
    );
}

/// Builds the app every native window runs, so `Ctrl+N` opens the same shell.
pub(crate) fn app_spec() -> AppSpec<State> {
    AppSpec::<State> {
        scenes: &[
            ("inline-page", inline_page),
            ("context-menu", context_menu_scene),
            ("hacker-news", hacker_news),
            ("rust-lang", rust_lang),
            ("wikipedia", wikipedia),
        ],
        poll: Some(state::poll),
        on_key: Some(state::on_key),
        ..AppSpec::new(
            "Megi — Rune Shell",
            (1280.0, 800.0),
            state::init_state,
            view::view,
        )
    }
}

fn main() {
    rune::run(app_spec());
}

#[cfg(test)]
mod stress;
