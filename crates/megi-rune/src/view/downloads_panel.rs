//! Downloads panel: the files the shell has written, newest first.
//!
//! Split out of `content.rs` when the page module crossed the 500-line cap; the panel is
//! self-contained, so it moves without touching the page viewport around it.

use rune::tok::type_;
use rune::{Color, El, col, el, row, text};

use super::tokens::{
    RADIUS_MD, SHADOW_MD_BLUR, SHADOW_MD_SPREAD, accent, border, hover, muted, muted_dim,
};
use super::{tokens::panel as panel_fill, truncate_chars};
use crate::state::State;

/// The floating downloads list, shown while the panel is open.
pub(super) fn panel(s: &State) -> El {
    let mut list = col()
        .key("downloads-panel")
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
                .child(
                    text("Descargas")
                        .font(type_::LABEL)
                        .color(muted())
                        .grow(1.0),
                )
                .child(
                    el().key("downloads-clear")
                        .role("button")
                        .focusable(true)
                        .press_on_return()
                        .size(24.0, 24.0)
                        .radius(6.0)
                        .center()
                        .hover_fill(hover())
                        .on_press(|st: &mut State| st.clear_downloads())
                        .child(text("Limpiar").font(type_::LABEL).color(muted())),
                )
                .child(
                    el().key("downloads-close")
                        .role("button")
                        .focusable(true)
                        .press_on_return()
                        .size(24.0, 24.0)
                        .radius(6.0)
                        .center()
                        .hover_fill(hover())
                        .on_press(|st: &mut State| st.close_downloads_panel())
                        .label("Cerrar")
                        .child(super::close_glyph(12.0, muted())),
                ),
        );
    if let Some(error) = s.downloads_error.clone() {
        list = list.child(
            text(truncate_chars(&error, 56))
                .font(type_::LABEL)
                .color(accent()),
        );
    }
    if s.downloads.entries().is_empty() {
        list = list.child(
            text("Sin descargas todavía.")
                .font(type_::LABEL)
                .color(muted_dim()),
        );
    }
    for (index, entry) in s.downloads.entries().iter().take(12).enumerate() {
        let id = entry.id;
        let is_active = entry.is_active();
        let status = entry.status_label();
        let mut row_col = col()
            .key(format!("download-{index}"))
            .w_full()
            .gap(3.0)
            .radius(6.0)
            .px(6.0)
            .py(5.0)
            .hover_fill(hover())
            .child(
                text(truncate_chars(&entry.name, 40))
                    .font(type_::LABEL)
                    .color(Color::WHITE),
            )
            .child(
                text(truncate_chars(&status, 48))
                    .font(type_::LABEL)
                    .color(muted_dim()),
            );

        if is_active {
            let pct = entry.progress_fraction().unwrap_or(0.0).clamp(0.05, 1.0);
            row_col = row_col.child(
                el().key(format!("download-progress-{index}"))
                    .w_full()
                    .h(4.0)
                    .radius(2.0)
                    .fill(border())
                    .child(el().w(300.0 * pct).h(4.0).radius(2.0).fill(accent())),
            );
        }

        let mut actions = row().gap(6.0).items_center();
        if is_active {
            actions = actions.child(
                el().key(format!("download-cancel-{index}"))
                    .role("button")
                    .label("Cancelar descarga")
                    .focusable(true)
                    .press_on_return()
                    .radius(5.0)
                    .px(6.0)
                    .py(2.0)
                    .hover_fill(hover())
                    .on_press(move |st: &mut State| st.cancel_download(id))
                    .child(text("Cancelar").font(type_::LABEL).color(muted())),
            );
        } else {
            actions = actions
                .child(
                    el().key(format!("download-open-{index}"))
                        .role("button")
                        .label("Abrir archivo")
                        .focusable(true)
                        .press_on_return()
                        .radius(5.0)
                        .px(6.0)
                        .py(2.0)
                        .hover_fill(hover())
                        .on_press(move |st: &mut State| st.open_download_file(index))
                        .child(text("Abrir").font(type_::LABEL).color(muted())),
                )
                .child(
                    el().key(format!("download-folder-{index}"))
                        .role("button")
                        .label("Mostrar en carpeta")
                        .focusable(true)
                        .press_on_return()
                        .radius(5.0)
                        .px(6.0)
                        .py(2.0)
                        .hover_fill(hover())
                        .on_press(move |st: &mut State| st.reveal_download_folder(index))
                        .child(text("Carpeta").font(type_::LABEL).color(muted())),
                );
        }
        list = list.child(row_col.child(actions));
    }
    list
}
