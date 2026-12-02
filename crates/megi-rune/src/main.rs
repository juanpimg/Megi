#![forbid(unsafe_code)]

mod a11y_audit;
mod a11y_contrast;
mod state;
mod view;

use rune::AppSpec;
use state::State;

fn inline_page(s: &mut State) {
    s.navigate_blocking("data:text/html,<h1 style='font:48px sans-serif'>Puente OK</h1>");
}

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
        ],
        poll: Some(state::poll),
        on_key: Some(state::on_key),
        ..AppSpec::new(
            "Megi — Rune Shell",
            (1280.0, 800.0),
            State::default,
            view::view,
        )
    }
}

fn main() {
    rune::run(app_spec());
}

#[cfg(test)]
mod stress;
