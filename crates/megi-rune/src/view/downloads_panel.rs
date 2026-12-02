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
                        .size(22.0, 22.0)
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
                        .size(22.0, 22.0)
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
        list = list.child(
            col()
                .key(format!("download-{index}"))
                .w_full()
                .gap(1.0)
                .radius(6.0)
                .px(6.0)
                .py(4.0)
                .hover_fill(hover())
                .child(
                    text(truncate_chars(&entry.name, 40))
                        .font(type_::LABEL)
                        .color(Color::WHITE),
                )
                .child(
                    text(truncate_chars(&entry.url, 52))
                        .font(type_::LABEL)
                        .color(muted_dim()),
                ),
        );
    }
    list
}
