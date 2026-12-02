//! Shared popup menu shell and items for link, tab, and app menus.

use rune::{Color, El, Transition, col, el, oklcha, text};

use super::tokens::*;
use crate::state::{CONTEXT_MENU_H, CONTEXT_MENU_W, MENU_4_H, State};

fn menu_item<F: Fn(&mut State, f64) + 'static>(
    label: &'static str,
    key: &'static str,
    hover_color: Color,
    action: F,
) -> El {
    el().key(key)
        .role("menuitem")
        .w(CONTEXT_MENU_W - 10.0)
        .px(12.0)
        .py(9.0)
        .radius(6.0)
        .press_scale(0.98)
        .hover_fill(hover_color)
        .press_scale(0.98)
        .motion(crate::state::prefs::motion())
        .on_press_tx(move |st: &mut State, tx: &mut rune::Tx| action(st, tx.clock()))
        .child(text(label).font(TEXT_MENU).color(Color::WHITE))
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
        "Abrir en nueva pestaña",
        "ctx-new-tab",
        hover_color,
        |st, _now| st.context_open_in_new_tab(),
    ))
    .child(menu_item(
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
        "Duplicar pestaña",
        "tctx-duplicate",
        hover_color,
        move |st, _now| {
            st.duplicate_tab(tab_id);
            st.close_tab_context_menu();
        },
    ))
    .child(menu_item(
        "Cerrar pestaña",
        "tctx-close",
        hover_color,
        move |st, _now| {
            st.close_tab(tab_id);
            st.close_tab_context_menu();
        },
    ))
    .child(menu_item(
        "Cerrar otras",
        "tctx-close-others",
        hover_color,
        move |st, _now| {
            st.close_other_tabs(tab_id);
            st.close_tab_context_menu();
        },
    ))
    .child(menu_item(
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
    menu_shell("app-menu", *x, *y, MENU_4_H, bg, State::close_app_menu)
        .child(menu_item(
            "Nueva pestaña",
            "am-new-tab",
            hover_color,
            |st, _now| {
                st.new_tab();
                st.close_app_menu();
            },
        ))
        .child(menu_item(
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
            "Reabrir cerrada",
            "am-reopen",
            hover_color,
            |st, _now| {
                st.reopen_last_closed();
                st.close_app_menu();
            },
        ))
        .child(menu_item(
            "Historial",
            "am-history",
            hover_color,
            |st, _now| {
                st.toggle_history_panel();
                st.close_app_menu();
            },
        ))
        .child(menu_item(
            "Marcadores",
            "am-bookmarks",
            hover_color,
            |st, _now| {
                st.toggle_bookmarks_panel();
                st.close_app_menu();
            },
        ))
        .child(menu_item(
            "Ajustes",
            "am-settings",
            hover_color,
            |st, _now| {
                st.toggle_settings_panel();
                st.close_app_menu();
            },
        ))
        .child(menu_item(
            "Descargas",
            "am-downloads",
            hover_color,
            |st, _now| {
                st.toggle_downloads_panel();
                st.close_app_menu();
            },
        ))
        .child(menu_item(
            "DevTools",
            "am-devtools",
            hover_color,
            |st, _now| {
                st.toggle_devtools();
                st.close_app_menu();
            },
        ))
        .child(menu_item(
            "Atajos de teclado",
            "am-help",
            hover_color,
            |st, _now| {
                st.toggle_help_panel();
                st.close_app_menu();
            },
        ))
        .child(menu_item(
            "Descargar página",
            "am-download-page",
            hover_color,
            |st, _now| {
                st.download_current_page();
                st.close_app_menu();
            },
        ))
        .child(menu_item(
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
            "Buscar en página",
            "am-find",
            hover_color,
            |st, _now| {
                st.open_find_bar();
                st.close_app_menu();
            },
        ))
        .child(menu_item(
            "Acercar",
            "am-zoom-in",
            hover_color,
            |st, _now| {
                st.zoom_in();
                st.close_app_menu();
            },
        ))
        .child(menu_item(
            "Alejar",
            "am-zoom-out",
            hover_color,
            |st, _now| {
                st.zoom_out();
                st.close_app_menu();
            },
        ))
        .child(menu_item(
            "Restablecer zoom",
            "am-zoom-reset",
            hover_color,
            |st, _now| {
                st.zoom_reset();
                st.close_app_menu();
            },
        ))
}
