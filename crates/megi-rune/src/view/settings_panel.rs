//! Settings panel: the preferences the shell honours, toggled in place.
//!
//! Each row either cycles a value (the search engine) or flips a switch (the loading bar), and
//! every change is written to disk immediately, so there is no Save button to forget.

use rune::tok::type_;
use rune::{Color, El, col, el, row, text};

use super::tokens::panel as panel_fill;
use super::tokens::{
    RADIUS_MD, SHADOW_MD_BLUR, SHADOW_MD_SPREAD, accent, border, hover, muted, muted_dim,
};
use crate::state::State;

/// The floating settings list, shown while the panel is open.
pub(super) fn panel(s: &State) -> El {
    let on = if s.settings.show_loading_bar {
        "Sí"
    } else {
        "No"
    };
    col()
        .key("settings-panel")
        .pin(None, Some(8.0), Some(8.0), None)
        .w(340.0)
        .radius(RADIUS_MD)
        .padding(8.0)
        .gap(4.0)
        .fill(panel_fill())
        .border(1.0, border())
        .shadow(
            SHADOW_MD_BLUR,
            SHADOW_MD_SPREAD,
            rune::oklcha(0.0, 0.0, 0.0, 0.45),
        )
        .child(
            row()
                .w_full()
                .items_center()
                .gap(8.0)
                .child(text("Ajustes").font(type_::LABEL).color(muted()).grow(1.0))
                .child(
                    el().key("settings-close")
                        .role("button")
                        .focusable(true)
                        .press_on_return()
                        .size(22.0, 22.0)
                        .radius(6.0)
                        .center()
                        .hover_fill(hover())
                        .on_press(|st: &mut State| st.close_settings_panel())
                        .label("Cerrar")
                        .child(super::close_glyph(12.0, muted())),
                ),
        )
        .child(
            row()
                .key("settings-engine")
                .role("button")
                .focusable(true)
                .press_on_return()
                .w_full()
                .items_center()
                .gap(8.0)
                .radius(6.0)
                .px(6.0)
                .py(6.0)
                .hover_fill(hover())
                .on_press(|st: &mut State| st.cycle_search_engine())
                .child(
                    col()
                        .grow(1.0)
                        .min_w(0.0)
                        .gap(1.0)
                        .child(
                            text("Motor de búsqueda")
                                .font(type_::LABEL)
                                .color(Color::WHITE),
                        )
                        .child(
                            text("se usa cuando lo escrito no es una URL")
                                .font(type_::LABEL)
                                .color(muted_dim()),
                        ),
                )
                .child(
                    text(s.settings.search_engine.label())
                        .font(type_::LABEL)
                        .color(accent()),
                ),
        )
        .child(
            row()
                .key("settings-theme")
                .role("button")
                .focusable(true)
                .press_on_return()
                .w_full()
                .items_center()
                .gap(8.0)
                .radius(6.0)
                .px(6.0)
                .py(6.0)
                .hover_fill(hover())
                .on_press(|st: &mut State| st.toggle_theme())
                .child(
                    col()
                        .grow(1.0)
                        .min_w(0.0)
                        .gap(1.0)
                        .child(text("Tema").font(type_::LABEL).color(Color::WHITE))
                        .child(
                            text("oscuro o claro, sin reiniciar")
                                .font(type_::LABEL)
                                .color(muted_dim()),
                        ),
                )
                .child(
                    text(match s.settings.theme {
                        crate::state::Theme::Dark => "Oscuro",
                        crate::state::Theme::Light => "Claro",
                    })
                    .font(type_::LABEL)
                    .color(accent()),
                ),
        )
        .child(
            row()
                .key("settings-loading-bar")
                .role("button")
                .focusable(true)
                .press_on_return()
                .w_full()
                .items_center()
                .gap(8.0)
                .radius(6.0)
                .px(6.0)
                .py(6.0)
                .hover_fill(hover())
                .on_press(|st: &mut State| st.toggle_loading_bar())
                .child(
                    col()
                        .grow(1.0)
                        .min_w(0.0)
                        .gap(1.0)
                        .child(
                            text("Barra de carga")
                                .font(type_::LABEL)
                                .color(Color::WHITE),
                        )
                        .child(
                            text("franja superior mientras se pinta")
                                .font(type_::LABEL)
                                .color(muted_dim()),
                        ),
                )
                .child(text(on).font(type_::LABEL).color(accent())),
        )
}
