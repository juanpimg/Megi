//! Shared popup menu shell and items for link, tab, and app menus.

use rune::{Color, El, Transition, col, el, oklcha, row, text};

use super::icon;
use super::tokens::*;
use crate::state::{CONTEXT_MENU_H, CONTEXT_MENU_W, MENU_4_H, MENU_APP_H, State};

/// A 14 px glyph for the menu row, or `None` for an entry without one.
fn menu_icon(key: &str) -> Option<&'static str> {
    Some(match key {
        "ctx-new-tab" | "am-new-tab" => "M12 5 V19 M5 12 H19",
        "ctx-copy" => "M8 8 H18 V20 H8 Z M6 16 H4 V4 H14 V6",
        "tctx-duplicate" => "M8 4 H20 V16 H8 Z M4 8 V20 H16",
        "tctx-close" | "am-close-tab" => "M7 7 L17 17 M17 7 L7 17",
        "tctx-close-others" | "tctx-close-right" => "M5 7 L15 17 M15 7 L5 17 M18 5 V19",
        "am-reopen" => "M4 12 A8 8 0 1 0 7 6 M4 4 V10 H10",
        "am-history" => "M12 7 V12 L15 14 M4 12 A8 8 0 1 0 6 6 M4 4 V10 H10",
        "am-bookmarks" => {
            "M12 4 L14.5 9.5 L20.5 10.2 L16 14.3 L17.3 20.2 L12 17.2 L6.7 20.2 L8 14.3 L3.5 10.2 L9.5 9.5 Z"
        }
        "am-settings" => "M4 7 H20 M4 12 H20 M4 17 H20",
        "am-downloads" | "am-download-page" => "M12 4 V15 M7 10 L12 15 L17 10 M5 19 H19",
        "am-devtools" => "M9 8 L5 12 L9 16 M15 8 L19 12 L15 16",
        "am-help" => "M9.5 9 A2.5 2.5 0 1 1 12.5 11.5 C11.5 12.5 12 13 12 14 M12 18 V18.5",
        "am-share" => "M12 16 V4 M8 8 L12 4 L16 8 M5 14 V20 H19 V14",
        "am-find" => "M10 4 A6 6 0 1 0 10 16 A6 6 0 0 0 10 4 M15 15 L20 20",
        "am-zoom-in" => "M10 4 A6 6 0 1 0 10 16 A6 6 0 0 0 10 4 M15 15 L20 20 M7 10 H13 M10 7 V13",
        "am-zoom-out" => "M10 4 A6 6 0 1 0 10 16 A6 6 0 0 0 10 4 M15 15 L20 20 M7 10 H13",
        "am-zoom-reset" => "M10 4 A6 6 0 1 0 10 16 A6 6 0 0 0 10 4 M15 15 L20 20 M7 10 H13",
        _ => return None,
    })
}

/// Keyboard hint shown at the right edge of a menu row.
///
/// Mirrors the bindings the shell actually handles (`state::input::on_shortcut`),
/// so the menu can never advertise a chord that does nothing.
fn shortcut_for(key: &str) -> Option<&'static str> {
    Some(match key {
        "am-new-tab" => "Ctrl+T",
        "am-close-tab" | "tctx-close" => "Ctrl+W",
        "am-reopen" => "Ctrl+Shift+T",
        "am-history" => "Ctrl+H",
        "am-bookmarks" => "Ctrl+Shift+O",
        "am-settings" => "Ctrl+,",
        "am-downloads" => "Ctrl+J",
        "am-devtools" => "Ctrl+Shift+I",
        "am-help" => "Ctrl+?",
        "am-find" => "Ctrl+F",
        "am-zoom-in" => "Ctrl++",
        "am-zoom-out" => "Ctrl+-",
        "am-zoom-reset" => "Ctrl+0",
        _ => return None,
    })
}

fn menu_item<F: Fn(&mut State, f64) + 'static>(
    s: &State,
    label: &'static str,
    key: &'static str,
    hover_color: Color,
    action: F,
) -> El {
    let lifted = s.hover_lift == Some(key);
    let mut item = el()
        .key(key)
        .role("menuitem")
        .focusable(true)
        .focus_selected(matches!(
            key,
            "am-new-tab" | "ctx-new-tab" | "tctx-duplicate"
        ))
        .press_on_return()
        .w(CONTEXT_MENU_W - 10.0)
        .px(12.0)
        .py(9.0)
        .radius(6.0)
        .offset(0.0, if lifted { -1.0 } else { 0.0 })
        .hover_fill(hover_color)
        .press_fill(accent().alpha(0.14))
        .press_scale(0.98)
        .motion(crate::state::prefs::motion())
        .on_hover_change(move |st: &mut State, hovered: bool, _tx: &mut rune::Tx| {
            if hovered {
                st.hover_lift = Some(key);
            } else if st.hover_lift == Some(key) {
                st.hover_lift = None;
            }
        })
        .on_press_tx(move |st: &mut State, tx: &mut rune::Tx| action(st, tx.clock()));
    if lifted {
        item = item.shadow(SHADOW_SM_BLUR, SHADOW_SM_SPREAD, panel_shadow());
    }
    let mut row = row()
        .w_full()
        .items_center()
        .gap(8.0)
        .child(match menu_icon(key) {
            Some(path) => icon(path, 14.0, muted()),
            None => el().size(14.0, 14.0),
        })
        .child(text(label).font(TEXT_MENU).color(foreground()));
    if let Some(hint) = shortcut_for(key) {
        row = row
            .child(el().grow(1.0))
            .child(text(hint).font(TEXT_MENU).color(muted_dim()));
    }
    item.child(row)
}

fn menu_shell(
    key: &'static str,
    x: f32,
    y: f32,
    height: f32,
    bg: Color,
    dismiss: fn(&mut State),
) -> El {
    col()
        .key(key)
        .role("menu")
        .focus_group()
        .modal(false, dismiss)
        .absolute(x, y)
        .w(CONTEXT_MENU_W)
        .padding(5.0)
        .radius(10.0)
        .fill(bg)
        .motion(crate::state::prefs::motion())
        .transition(Transition::scale(0.98).combined(Transition::opacity()))
        .shadow(
            SHADOW_MD_BLUR,
            SHADOW_MD_SPREAD,
            oklcha(0.0, 0.0, 0.0, 0.45),
        )
        .on_any_press(move |st: &mut State, _btn, p: rune::PointerEvent, _tx| {
            if p.x < 0.0 || p.y < 0.0 || p.x > CONTEXT_MENU_W || p.y > height {
                dismiss(st);
            }
        })
}

pub(super) fn context_menu(s: &State, bg: Color, hover_color: Color) -> El {
    let Some((_, x, y)) = &s.context_menu else {
        return el().key("context-menu-none");
    };
    menu_shell(
        "context-menu",
        *x,
        *y,
        CONTEXT_MENU_H,
        bg,
        State::close_context_menu,
    )
    .child(menu_item(
        s,
        "Abrir en nueva pestaña",
        "ctx-new-tab",
        hover_color,
        |st, _now| st.context_open_in_new_tab(),
    ))
    .child(menu_item(
        s,
        "Copiar dirección",
        "ctx-copy",
        hover_color,
        |st, now| st.context_copy_url(now),
    ))
}

pub(super) fn tab_context_menu(s: &State, bg: Color, hover_color: Color) -> El {
    let Some((tab_id, x, y)) = &s.tab_context_menu else {
        return el().key("tab-context-menu-none");
    };
    let tab_id = *tab_id;
    menu_shell(
        "tab-context-menu",
        *x,
        *y,
        MENU_4_H,
        bg,
        State::close_tab_context_menu,
    )
    .child(menu_item(
        s,
        "Duplicar pestaña",
        "tctx-duplicate",
        hover_color,
        move |st, _now| {
            st.duplicate_tab(tab_id);
            st.close_tab_context_menu();
        },
    ))
    .child(menu_item(
        s,
        "Cerrar pestaña",
        "tctx-close",
        hover_color,
        move |st, _now| {
            st.close_tab(tab_id);
            st.close_tab_context_menu();
        },
    ))
    .child(menu_item(
        s,
        "Cerrar otras",
        "tctx-close-others",
        hover_color,
        move |st, _now| {
            st.close_other_tabs(tab_id);
            st.close_tab_context_menu();
        },
    ))
    .child(menu_item(
        s,
        "Cerrar a la derecha",
        "tctx-close-right",
        hover_color,
        move |st, _now| {
            st.close_tabs_to_right(tab_id);
            st.close_tab_context_menu();
        },
    ))
}

pub(super) fn app_menu(s: &State, bg: Color, hover_color: Color) -> El {
    let Some((x, y)) = &s.app_menu else {
        return el().key("app-menu-none");
    };
    menu_shell("app-menu", *x, *y, MENU_APP_H, bg, State::close_app_menu)
        .child(menu_item(
            s,
            "Nueva pestaña",
            "am-new-tab",
            hover_color,
            |st, _now| {
                st.new_tab();
                st.close_app_menu();
            },
        ))
        .child(menu_item(
            s,
            "Cerrar pestaña",
            "am-close-tab",
            hover_color,
            |st, _now| {
                let id = st.tab().id;
                st.close_tab(id);
                st.close_app_menu();
            },
        ))
        .child(menu_item(
            s,
            "Reabrir cerrada",
            "am-reopen",
            hover_color,
            |st, _now| {
                st.reopen_last_closed();
                st.close_app_menu();
            },
        ))
        .child(menu_item(
            s,
            "Historial",
            "am-history",
            hover_color,
            |st, _now| {
                st.toggle_history_panel();
                st.close_app_menu();
            },
        ))
        .child(menu_item(
            s,
            "Marcadores",
            "am-bookmarks",
            hover_color,
            |st, _now| {
                st.toggle_bookmarks_panel();
                st.close_app_menu();
            },
        ))
        .child(menu_item(
            s,
            "Ajustes",
            "am-settings",
            hover_color,
            |st, _now| {
                st.toggle_settings_panel();
                st.close_app_menu();
            },
        ))
        .child(menu_item(
            s,
            "Descargas",
            "am-downloads",
            hover_color,
            |st, _now| {
                st.toggle_downloads_panel();
                st.close_app_menu();
            },
        ))
        .child(menu_item(
            s,
            "DevTools",
            "am-devtools",
            hover_color,
            |st, _now| {
                st.toggle_devtools();
                st.close_app_menu();
            },
        ))
        .child(menu_item(
            s,
            "Atajos de teclado",
            "am-help",
            hover_color,
            |st, _now| {
                st.toggle_help_panel();
                st.close_app_menu();
            },
        ))
        .child(menu_item(
            s,
            "Descargar página",
            "am-download-page",
            hover_color,
            |st, _now| {
                st.download_current_page();
                st.close_app_menu();
            },
        ))
        .child(menu_item(
            s,
            "Compartir URL",
            "am-share",
            hover_color,
            |st, now| {
                let url = st.tab().loaded_url.clone();
                st.copy_to_clipboard(&url, now, "Compartir: enlace copiado");
                st.close_app_menu();
            },
        ))
        .child(menu_item(
            s,
            "Buscar en página",
            "am-find",
            hover_color,
            |st, _now| {
                st.open_find_bar();
                st.close_app_menu();
            },
        ))
        .child(menu_item(
            s,
            "Acercar",
            "am-zoom-in",
            hover_color,
            |st, _now| {
                st.zoom_in();
                st.close_app_menu();
            },
        ))
        .child(menu_item(
            s,
            "Alejar",
            "am-zoom-out",
            hover_color,
            |st, _now| {
                st.zoom_out();
                st.close_app_menu();
            },
        ))
        .child(menu_item(
            s,
            "Restablecer zoom",
            "am-zoom-reset",
            hover_color,
            |st, _now| {
                st.zoom_reset();
                st.close_app_menu();
            },
        ))
}
