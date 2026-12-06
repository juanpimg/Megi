//! Toolbar: navigation, address bar and the window actions.

use rune::tok::type_;
use rune::{Color, El, Key, el, oklcha, row, text, text_input};

use super::tokens::*;
use super::{icon, spinner};
use crate::state::{State, UrlSecurity, url_security};

fn security_icon(kind: UrlSecurity) -> El {
    match kind {
        UrlSecurity::Secure => icon(
            "M7 11 V8 A5 5 0 0 1 17 8 V11 M5 11 H19 V20 H5 Z",
            13.0,
            success(),
        ),
        UrlSecurity::Insecure => icon("M12 4 L21 19 H3 Z M12 10 V14 M12 17 V17.5", 13.0, warning()),
        UrlSecurity::Local => icon("M7 4 H14 L18 8 V20 H7 Z M14 4 V8 H18", 13.0, muted()),
    }
}

/// The accessible name of a chrome control, keyed by its element key.
///
/// The toolbar is icon-only, so the visual label cannot double as the accessible one: a screen
/// reader would otherwise announce "botón" seven times in a row. Keys are stable, so this table
/// is the single place that decides what each control is called.
fn label_for(key: &str) -> &'static str {
    match key {
        "back" => "Atrás",
        "forward" => "Adelante",
        "reload" => "Recargar",
        "bookmark" => "Marcador",
        "downloads" => "Descargas",
        "share" => "Compartir",
        "menu" => "Menú",
        "tab-new" => "Nueva pestaña",
        _ => "Botón",
    }
}

/// Keyboard hint shown in the button's tooltip.
fn keys_for(key: &str) -> &'static [&'static str] {
    match key {
        "back" => &["Alt", "←"],
        "forward" => &["Alt", "→"],
        "reload" => &["Ctrl", "R"],
        "bookmark" => &["Ctrl", "D"],
        "downloads" => &["Ctrl", "J"],
        "share" => &[],
        "menu" => &[],
        "tab-new" => &["Ctrl", "T"],
        _ => &[],
    }
}

pub(super) fn tool_button(
    s: &State,
    key: &'static str,
    glyph: El,
    enabled: bool,
    action: fn(&mut State, f64),
) -> El {
    let mut base = el()
        .key(key)
        .role("button")
        .focusable(true)
        .press_on_return()
        .label(label_for(key))
        .help(label_for(key))
        .help_keys(keys_for(key).iter().copied())
        .size(TOOL_BUTTON_SIZE, TOOL_BUTTON_SIZE)
        .radius(RADIUS_MD)
        .center()
        .fill(Color::TRANSPARENT)
        .no_focus_ring()
        .on_focus_within_change(move |st: &mut State, within: bool, tx: &mut rune::Tx| {
            if within {
                st.focus_rings.insert(key, tx.clock());
            } else {
                st.focus_rings.remove(key);
            }
        })
        .press_scale(0.98)
        .motion(crate::state::prefs::motion());
    if let Some(alpha) = s.focus_fade(key) {
        base = base.child(
            el().key(format!("focus-ring-{key}"))
                .absolute(-2.0, -2.0)
                .size(TOOL_BUTTON_SIZE + 4.0, TOOL_BUTTON_SIZE + 4.0)
                .radius(RADIUS_MD + 2.0)
                .border(2.0, focus_ring().alpha(alpha)),
        );
    }
    if let Some((x, y, progress)) = s.ripple(key) {
        let diameter = 10.0 + 22.0 * progress;
        base = base.child(
            el().key(format!("ripple-{key}"))
                .absolute(x - diameter / 2.0, y - diameter / 2.0)
                .size(diameter, diameter)
                .radius(diameter / 2.0)
                .fill(accent().alpha(0.30 * (1.0 - progress))),
        );
    }
    if !enabled {
        return base.child(glyph);
    }
    base.hover_fill(hover())
        .press_fill(accent().alpha(0.18))
        .on_press_tx(move |st: &mut State, tx: &mut rune::Tx| {
            st.start_ripple(key, tx);
            action(st, tx.clock());
        })
        .child(glyph)
}

fn action_back(s: &mut State, _now: f64) {
    s.back();
}
fn action_forward(s: &mut State, _now: f64) {
    s.forward();
}
fn action_reload(s: &mut State, _now: f64) {
    s.reload();
}
pub(super) fn action_new_tab(s: &mut State, _now: f64) {
    s.new_tab();
}
fn action_share(s: &mut State, now: f64) {
    let url = s.tab().loaded_url.clone();
    s.copy_to_clipboard(&url, now, "Compartir: enlace copiado");
}
fn action_bookmark(s: &mut State, _now: f64) {
    s.toggle_bookmark();
}
fn action_menu(s: &mut State, _now: f64) {
    s.toggle_app_menu_right();
}

fn address_bar(s: &State) -> El {
    let sec = url_security(&s.tab().loaded_url);
    row()
        .key("address-bar")
        .h(ADDRESS_BAR_H)
        .grow(1.0)
        .max_w(640.0)
        .radius(RADIUS_INPUT)
        .fill(chrome_dark())
        .border(1.0, oklcha(1.0, 0.0, 0.0, 0.07))
        .items_center()
        .px(SPACING_MD)
        .gap(SPACING_SM)
        .child(security_icon(sec))
        .child(
            text_input(&s.tab().url_edit, TEXT_ADDRESS)
                .selection_color(accent().alpha(0.3))
                .key("url-input")
                .single_line()
                .reveal_caret_on_focus(true)
                .label("Dirección URL")
                .grow(1.0)
                .color(foreground())
                .on_focus_change(|st: &mut State, focused: bool, _tx| {
                    st.url_edit_focused = focused;
                    // Like every browser: focusing the address bar selects the whole
                    // URL, so typing replaces it; a second click then positions the caret.
                    if focused {
                        let len = st.tab().url_edit.text.len();
                        st.tab_mut().url_edit.set_selection(0, len);
                    }
                })
                .on_edit(|st: &mut State| &mut st.tab_mut().url_edit)
                .on_submit(|st: &mut State, tx| {
                    st.commit_url_bar();
                    tx.focus("page", false);
                })
                .on_input_key(|st: &mut State, ev: &rune::KeyEvent, tx| match ev.key {
                    Key::Enter => {
                        st.commit_url_bar();
                        tx.focus("page", false);
                        true
                    }
                    Key::Escape => {
                        st.restore_url_bar();
                        tx.focus("page", false);
                        true
                    }
                    _ => false,
                }),
        )
}

pub(super) fn toolbar(s: &State) -> El {
    let tab = s.tab();
    row()
        .key("toolbar")
        .role("toolbar")
        .h(TOOLBAR_H)
        .w_full()
        .fill(chrome())
        .shadow(
            SHADOW_SM_BLUR,
            SHADOW_SM_SPREAD,
            oklcha(0.0, 0.0, 0.0, 0.35),
        )
        .items_center()
        .px(TOOLBAR_PX)
        .gap(TOOLBAR_GAP)
        .child(tool_button(
            s,
            "back",
            icon(
                "M15 5 L8 12 L15 19",
                18.0,
                if tab.can_back { muted() } else { muted_dim() },
            ),
            tab.can_back,
            action_back,
        ))
        .child(tool_button(
            s,
            "forward",
            icon(
                "M9 5 L16 12 L9 19",
                18.0,
                if tab.can_forward {
                    muted()
                } else {
                    muted_dim()
                },
            ),
            tab.can_forward,
            action_forward,
        ))
        .child(tool_button(
            s,
            "reload",
            if tab.loading {
                spinner(17.0, muted()).key("reload-spinner")
            } else {
                icon("M20 12 A8 8 0 1 1 17 6 M20 4 V10 H14", 17.0, muted())
            },
            true,
            action_reload,
        ))
        .child(
            row()
                .grow(1.0)
                .min_w(0.0)
                .justify_center()
                .child(address_bar(s)),
        )
        .child(if (s.zoom - 1.0).abs() > 0.01 {
            el().key("zoom-indicator")
                .role("button")
                .label("Restablecer zoom al 100%")
                .focusable(true)
                .press_on_return()
                .radius(RADIUS_MD)
                .px(6.0)
                .py(3.0)
                .hover_fill(hover())
                .on_press(|st: &mut State| st.zoom_reset())
                .child(
                    text(format!("{:.0}%", s.zoom * 100.0))
                        .font(type_::LABEL)
                        .color(muted()),
                )
        } else {
            el().key("zoom-indicator-none")
        })
        .child(tool_button(
            s,
            "bookmark",
            icon(
                "M12 4 L14.5 9.5 L20.5 10.2 L16 14.3 L17.3 20.2 L12 17.2 L6.7 20.2 L8 14.3 L3.5 10.2 L9.5 9.5 Z",
                17.0,
                if s.current_is_bookmarked() {
                    accent()
                } else {
                    muted()
                },
            ),
            true,
            action_bookmark,
        ))
        .child(tool_button(
            s,
            "share",
            icon(
                "M12 16 V4 M8 8 L12 4 L16 8 M5 14 V20 H19 V14",
                17.0,
                muted(),
            ),
            true,
            action_share,
        ))
        .child(if s.active_downloads_count() > 0 {
            el().key("downloads-badge")
                .role("button")
                .label("Descargas activas")
                .focusable(true)
                .press_on_return()
                .radius(RADIUS_PILL)
                .px(7.0)
                .py(3.0)
                .fill(accent())
                .on_press(|st: &mut State| st.toggle_downloads_panel())
                .child(
                    text(format!("↓ {}", s.active_downloads_count()))
                        .font(type_::LABEL)
                        .color(Color::BLACK),
                )
        } else {
            el().key("downloads-badge-none")
        })
        .child(tool_button(
            s,
            "menu",
            icon("M4 7 H20 M4 12 H20 M4 17 H20", 18.0, muted()),
            true,
            action_menu,
        ))
}
