//! Minimal browser shell view: toolbar + responsive tabs + rendered page + overlays.

mod bookmarks_panel;
mod content;
mod devtools_panel;
mod downloads_panel;
mod help_panel;
mod history_panel;
mod menus;
mod overlay;
mod settings_panel;
pub(crate) mod tokens;

use rune::{
    Color, Cx, El, Key, LoopSpec, MotionIntent, Shape, col, el, oklcha, row, text, text_input,
    tok::{self, type_},
};
use tokens::*;

use crate::state::{State, UrlSecurity, url_security};

pub(super) fn truncate_chars(s: &str, max: usize) -> String {
    let mut chars = s.chars();
    let head: String = chars.by_ref().take(max).collect();
    if chars.next().is_some() {
        format!("{head}…")
    } else {
        head
    }
}

fn icon(path: &'static str, size: f32, color: Color) -> El {
    let shape = Shape::new()
        .stroke_svg(path, 2.0, rune::LineCap::Round, color)
        .view_box(24.0, 24.0);
    el().size(size, size).shape(shape)
}

/// The close cross, drawn rather than typed: a text glyph renders at a different weight and
/// size per font, which is exactly what the plan's icon sizes exist to prevent.
pub(super) fn close_glyph(size: f32, color: Color) -> El {
    icon("M7 7 L17 17 M17 7 L7 17", size, color)
}

/// A rotating arc for a tab that is still loading.
fn spinner(size: f32, color: Color) -> El {
    let arc = Shape::new()
        .stroke_svg("M12 3 A9 9 0 0 1 21 12", 2.5, rune::LineCap::Round, color)
        .view_box(24.0, 24.0);
    el().size(size, size)
        .shape(arc)
        .motion_intent(MotionIntent::PULSE)
        .looping(LoopSpec::rotation(1.0))
}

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

fn tool_button(key: &'static str, glyph: El, enabled: bool, action: fn(&mut State, f64)) -> El {
    let base = el()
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
        .focus_ring(2.0, 2.0, focus_ring())
        .press_scale(0.98)
        .motion(crate::state::prefs::motion());
    if !enabled {
        return base.child(glyph);
    }
    base.hover_fill(hover())
        .on_press_tx(move |s: &mut State, tx: &mut rune::Tx| action(s, tx.clock()))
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
fn action_new_tab(s: &mut State, _now: f64) {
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
                .color(Color::WHITE)
                .on_focus_change(|st: &mut State, focused: bool, _tx| {
                    st.url_edit_focused = focused;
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

fn toolbar(s: &State) -> El {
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
            "menu",
            icon("M4 7 H20 M4 12 H20 M4 17 H20", 18.0, muted()),
            true,
            action_menu,
        ))
}

fn tab_strip(s: &State) -> El {
    let mut strip = row()
        .key("tab-strip")
        .role("tablist")
        .w_full()
        .h(TAB_STRIP_H)
        .fill(chrome_dark())
        .items_center()
        .px(TAB_PX)
        .gap(TAB_GAP);

    for (index, (active, tab)) in s.tab_strip().enumerate() {
        let id = tab.id;
        let drop_target = s
            .tab_drag
            .is_some_and(|drag| drag.from != drag.to && drag.to == index);
        // A tab with no title of its own (a fresh page, or one whose <title> is still
        // empty) reads as "Nueva pestaña" in muted type instead of an empty chip.
        let untitled = tab.title.trim().is_empty();
        let title = if untitled {
            "Nueva pestaña".to_owned()
        } else if tab.loading {
            truncate_chars(&tab.title, 18)
        } else {
            truncate_chars(&tab.title, 20)
        };
        strip = strip.child(
            el().key(format!("tab-{id}"))
                .role("button")
                .focusable(true)
                .press_on_return()
                .cursor(rune::Cursor::Pointer)
                .press_scale(0.97)
                .h(TAB_H)
                .grow(1.0)
                .min_w(48.0)
                .max_w(190.0)
                .radius(RADIUS_MD)
                .fill(if active { panel() } else { Color::TRANSPARENT })
                .border(if drop_target { 2.0 } else { 0.0 }, accent())
                .hover_fill(hover())
                .motion(s.motion)
                .on_drag(
                    move |st: &mut State, drag: &mut rune::Drag, tx: &mut rune::Tx| {
                        st.drag_tab(id, drag, tx);
                    },
                )
                .on_press(move |st: &mut State| st.select_tab(id))
                .on_secondary_press_local(move |st: &mut State, p: rune::PointerEvent, _tx| {
                    st.open_tab_context_menu(id, p.window_x, p.window_y);
                })
                .on_any_press(
                    move |st: &mut State, btn: rune::PointerButton, _p: rune::PointerEvent, _tx| {
                        if btn == rune::PointerButton::Middle {
                            st.close_tab(id);
                        }
                    },
                )
                .child(
                    col()
                        .w_full()
                        .h_full()
                        .child(
                            row()
                                .grow(1.0)
                                .min_w(0.0)
                                .items_center()
                                .justify_between()
                                .gap(TAB_ICON_GAP)
                                .px(TAB_PX)
                                .child({
                                    let mut label =
                                        row().items_center().gap(TAB_ICON_GAP).min_w(0.0);
                                    if tab.loading {
                                        label = label.child(
                                            spinner(11.0, accent())
                                                .key(format!("tab-spinner-{id}")),
                                        );
                                    } else if let Some(icon) = tab.favicon.as_ref() {
                                        label = label.child(
                                            el().size(TAB_ICON, TAB_ICON)
                                                .pixels_fit(icon, rune::SurfaceFit::Fill),
                                        );
                                    }
                                    label.child(
                                        text(title)
                                            .font(TEXT_TAB)
                                            .color(if untitled {
                                                muted()
                                            } else if active {
                                                tok::theme(true).text
                                            } else {
                                                muted()
                                            })
                                            .truncate(),
                                    )
                                })
                                .child(
                                    el().key(format!("tab-close-{id}"))
                                        .role("button")
                                        .focusable(true)
                                        .press_on_return()
                                        .size(TAB_CLOSE_SIZE, TAB_CLOSE_SIZE)
                                        .radius(RADIUS_MD)
                                        .center()
                                        .hover_fill(hover())
                                        .on_press(move |st: &mut State| st.close_tab(id))
                                        .label("Cerrar")
                                        .child(close_glyph(12.0, muted())),
                                ),
                        )
                        .child(if active {
                            el().key(format!("tab-accent-{id}"))
                                .w_full()
                                .h(2.0)
                                .radius(LOADING_BAR_H / 2.0)
                                .fill(accent())
                        } else {
                            el().key(format!("tab-accent-{id}"))
                        }),
                ),
        );
    }

    let can_add_tab = s.can_add_tab();
    strip.child(tool_button(
        "tab-new",
        icon(
            "M12 5 V19 M5 12 H19",
            TAB_ICON,
            if can_add_tab { muted() } else { muted_dim() },
        ),
        can_add_tab,
        action_new_tab,
    ))
}

pub fn view(s: &State, _cx: &mut Cx<State>) -> El {
    // One palette per frame: the tokens read the atomic, so the choice must land before any
    // builder asks for a colour.
    tokens::set_theme(match s.settings.theme {
        crate::state::Theme::Dark => tokens::ThemeMode::Dark,
        crate::state::Theme::Light => tokens::ThemeMode::Light,
    });
    let p = panel();
    let h = hover();
    let mut root = col()
        .key("root")
        .w_full()
        .h_full()
        .fill(chrome_dark())
        .on_key_preview(|st: &mut State, ev: &rune::KeyEvent, tx: &mut rune::Tx| {
            crate::state::on_shortcut(st, ev, tx)
        })
        .on_layout(|st: &mut State, r| {
            st.on_window_layout(r);
        });
    // Skip-link (plan 3.3): first focusable element, lets keyboard users jump
    // straight to the page content without tabbing through the whole chrome.
    root = root.child(
        el().key("skip-link")
            .role("link")
            .focusable(true)
            .press_on_return()
            .label("Saltar al contenido")
            .px(8.0)
            .py(4.0)
            .radius(6.0)
            .hover_fill(hover())
            .child(text("Saltar al contenido").font(type_::LABEL).color(muted())),
    );
    if !s.is_fullscreen() {
        root = root
            .child(toolbar(s))
            .child(if s.tab().loading {
                el().key("loading-bar").h(2.0).w_full().fill(accent())
            } else {
                el().key("loading-bar-idle").h(2.0).w_full()
            })
            .child(tab_strip(s));
    }
    root.child(
        row()
            .key("body")
            .grow(1.0)
            .min_h(0.0)
            .child(content::content_pane(s)),
    )
    .child(menus::context_menu(s, p, h))
    .child(menus::tab_context_menu(s, p, h))
    .child(menus::app_menu(s, p, h))
}
