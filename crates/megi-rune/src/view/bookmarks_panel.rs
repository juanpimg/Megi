//! Bookmarks panel: folders, ordering controls (`↑`/`↓`), and HTML import/export.

use rune::tok::type_;
use rune::{El, col, el, row, text};

use super::tokens::{
    RADIUS_MD, SHADOW_MD_BLUR, SHADOW_MD_SPREAD, border, foreground, hover, muted, muted_dim,
    panel as panel_fill,
};
use super::{close_glyph, truncate_chars};
use crate::state::State;

fn action_pill(key: &'static str, label: &'static str, action: fn(&mut State)) -> El {
    el().key(key)
        .role("button")
        .label(label)
        .focusable(true)
        .press_on_return()
        .radius(6.0)
        .px(7.0)
        .py(3.0)
        .hover_fill(hover())
        .on_press(action)
        .child(text(label).font(type_::LABEL).color(muted()))
}

fn mini_btn(
    key: String,
    accessible: &'static str,
    glyph: &'static str,
    action: impl Fn(&mut State) + 'static,
) -> El {
    el().key(key)
        .role("button")
        .label(accessible)
        .focusable(true)
        .press_on_return()
        .size(20.0, 20.0)
        .radius(5.0)
        .center()
        .hover_fill(hover())
        .on_press(action)
        .child(text(glyph).font(type_::LABEL).color(muted()))
}

/// Floating bookmarks panel with folder tags, ordering buttons and Netscape HTML I/O.
pub(super) fn panel(s: &State) -> El {
    let rows = s.bookmark_rows();
    let mut list = col()
        .key("bookmarks-panel")
        .pin(None, Some(8.0), Some(8.0), None)
        .w(360.0)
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
                .gap(4.0)
                .child(
                    text("Marcadores")
                        .font(type_::LABEL)
                        .color(muted())
                        .grow(1.0),
                )
                .child(action_pill(
                    "bookmarks-export",
                    "Exportar",
                    State::export_bookmarks_html,
                ))
                .child(action_pill(
                    "bookmarks-import",
                    "Importar",
                    State::import_bookmarks_html,
                ))
                .child(
                    el().key("bookmarks-close")
                        .role("button")
                        .label("Cerrar")
                        .focusable(true)
                        .press_on_return()
                        .size(24.0, 24.0)
                        .radius(6.0)
                        .center()
                        .hover_fill(hover())
                        .on_press(|st: &mut State| st.close_bookmarks_panel())
                        .child(close_glyph(12.0, muted())),
                ),
        );

    if rows.is_empty() {
        return list.child(
            text("Sin marcadores todavía: usa la estrella.")
                .font(type_::LABEL)
                .color(muted_dim()),
        );
    }

    for (index, (title, url, folder)) in rows.into_iter().enumerate() {
        let display_title = if folder.is_empty() {
            truncate_chars(&title, 34)
        } else {
            truncate_chars(&format!("[{folder}] {title}"), 34)
        };
        let display_url = truncate_chars(&url, 40);
        list = list.child(
            row()
                .key(format!("bookmark-{index}"))
                .role("button")
                .label(format!("Abrir marcador {display_title}"))
                .focusable(true)
                .press_on_return()
                .w_full()
                .items_center()
                .gap(4.0)
                .radius(6.0)
                .px(6.0)
                .py(4.0)
                .hover_fill(hover())
                .on_press(move |st: &mut State| st.open_bookmark(index))
                .child(
                    col()
                        .grow(1.0)
                        .min_w(0.0)
                        .gap(1.0)
                        .child(text(display_title).font(type_::LABEL).color(foreground()))
                        .child(text(display_url).font(type_::LABEL).color(muted_dim())),
                )
                .child(mini_btn(
                    format!("bookmark-folder-{index}"),
                    "Cambiar carpeta",
                    "📁",
                    move |st: &mut State| st.cycle_bookmark_folder(index),
                ))
                .child(mini_btn(
                    format!("bookmark-up-{index}"),
                    "Subir marcador",
                    "↑",
                    move |st: &mut State| st.move_bookmark_up(index),
                ))
                .child(mini_btn(
                    format!("bookmark-down-{index}"),
                    "Bajar marcador",
                    "↓",
                    move |st: &mut State| st.move_bookmark_down(index),
                ))
                .child(
                    el().key(format!("bookmark-remove-{index}"))
                        .role("button")
                        .label("Eliminar marcador")
                        .focusable(true)
                        .press_on_return()
                        .size(20.0, 20.0)
                        .radius(5.0)
                        .center()
                        .hover_fill(hover())
                        .on_press(move |st: &mut State| st.forget_bookmark(index))
                        .child(close_glyph(12.0, muted())),
                ),
        );
    }
    list
}
