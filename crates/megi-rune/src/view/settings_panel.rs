//! Settings panel: the preferences the shell honours, toggled in place.
//!
//! Grouped into General, Apariencia, Privacidad, Descargas and Atajos. Each row either cycles a
//! value or flips a switch, and every change is written to disk immediately, so there is no Save
//! button to forget. Informational rows (the download folder, the privacy note) are plain text.

use rune::tok::type_;
use rune::{Color, El, col, el, row, text};

use super::tokens::panel as panel_fill;
use super::tokens::{
    RADIUS_MD, SHADOW_MD_BLUR, SHADOW_MD_SPREAD, accent, border, hover, muted, muted_dim,
    panel_shadow,
};
use super::truncate_chars;
use crate::state::{State, Theme};

/// A quiet heading that groups the rows below it.
fn section(label: &str) -> El {
    text(label)
        .font(type_::LABEL)
        .color(muted_dim())
        .w_full()
        .pt(6.0)
}

/// One actionable row: title, one-line hint, and the current value on the right.
fn row_button<F>(
    key: &'static str,
    title: &'static str,
    hint: &'static str,
    value: String,
    action: F,
) -> El
where
    F: Fn(&mut State) + 'static,
{
    row()
        .key(key)
        .role("button")
        .focusable(true)
        .focus_selected(key == "settings-engine")
        .press_on_return()
        .w_full()
        .items_center()
        .gap(8.0)
        .radius(6.0)
        .px(6.0)
        .py(6.0)
        .hover_fill(hover())
        .on_press(move |st: &mut State| action(st))
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .gap(1.0)
                .child(text(title).font(type_::LABEL).color(Color::WHITE))
                .child(text(hint).font(type_::LABEL).color(muted_dim()).truncate()),
        )
        .child(text(value).font(type_::LABEL).color(accent()))
}

/// A read-only informational row.
fn info_row(key: &'static str, title: &'static str, detail: String) -> El {
    col()
        .key(key)
        .w_full()
        .gap(1.0)
        .px(6.0)
        .py(6.0)
        .child(text(title).font(type_::LABEL).color(Color::WHITE))
        .child(
            text(detail)
                .font(type_::LABEL)
                .color(muted_dim())
                .truncate(),
        )
}

/// The floating settings list, shown while the panel is open.
pub(super) fn panel(s: &State) -> El {
    let on = if s.settings.show_loading_bar {
        "Sí".to_owned()
    } else {
        "No".to_owned()
    };
    let theme = match s.settings.theme {
        Theme::Dark => "Oscuro",
        Theme::Light => "Claro",
    };
    col()
        .key("settings-panel")
        .pin(None, Some(8.0), Some(8.0), None)
        .w(340.0)
        .radius(RADIUS_MD)
        .padding(8.0)
        .gap(4.0)
        .role("list")
        .focus_group()
        .modal(false, State::close_settings_panel)
        .fill(panel_fill())
        .border(1.0, border())
        .shadow(SHADOW_MD_BLUR, SHADOW_MD_SPREAD, panel_shadow())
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
                        .size(24.0, 24.0)
                        .radius(6.0)
                        .center()
                        .hover_fill(hover())
                        .on_press(|st: &mut State| st.close_settings_panel())
                        .label("Cerrar")
                        .child(super::close_glyph(12.0, muted())),
                ),
        )
        .child(section("General"))
        .child(row_button(
            "settings-engine",
            "Motor de búsqueda",
            "se usa cuando lo escrito no es una URL",
            s.settings.search_engine.label().to_owned(),
            State::cycle_search_engine,
        ))
        .child(section("Apariencia"))
        .child(row_button(
            "settings-theme",
            "Tema",
            "oscuro o claro, sin reiniciar",
            theme.to_owned(),
            State::toggle_theme,
        ))
        .child(row_button(
            "settings-loading-bar",
            "Barra de carga",
            "franja superior mientras se pinta",
            on,
            State::toggle_loading_bar,
        ))
        .child(section("Privacidad"))
        .child(info_row(
            "settings-privacy",
            "Sin telemetría",
            "el historial y los marcadores se guardan solo en este equipo".to_owned(),
        ))
        .child(section("Descargas"))
        .child(info_row(
            "settings-downloads-dir",
            "Carpeta de descargas",
            truncate_chars(&s.downloads_dir.display().to_string(), 44),
        ))
        .child(section("Atajos"))
        .child(row_button(
            "settings-shortcuts",
            "Atajos de teclado",
            "la referencia completa, también con Ctrl+?",
            "Ver".to_owned(),
            |st| {
                st.close_settings_panel();
                st.toggle_help_panel();
            },
        ))
}
