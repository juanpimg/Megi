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
mod toolbar;

use rune::{
    Color, Cx, El, LoopSpec, MotionIntent, Shape, col, el, row, text,
    tok::{self, type_},
};
use tokens::*;
use toolbar::{action_new_tab, tool_button, toolbar};

use crate::state::State;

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
    el().size(size, size).pixel_snap(true).shape(shape)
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

fn tab_strip(s: &State) -> El {
    let mut strip = row()
        .key("tab-strip")
        .role("tablist")
        .w_full()
        .h(TAB_STRIP_H)
        .fill(chrome_dark())
        .items_center()
        .px(TAB_PX)
        .gap(TAB_GAP)
        .animate_layout();

    for (index, (active, tab)) in s.tab_strip().enumerate() {
        let id = tab.id;
        let drag = s.tab_drag;
        let drop_target = drag.is_some_and(|drag| drag.from != drag.to && drag.to == index);
        // While dragging, the pressed tab follows the pointer and its neighbours open the slot
        // it would land in; the offsets spring back when the move commits.
        let offset_x = drag.map_or(0.0, |drag| {
            if index == drag.from {
                drag.dx
            } else if drag.from < drag.to && index > drag.from && index <= drag.to {
                -drag.w
            } else if drag.from > drag.to && index >= drag.to && index < drag.from {
                drag.w
            } else {
                0.0
            }
        });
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
                .offset(offset_x, 0.0)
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
                                    } else {
                                        // Favicon placeholder: a muted globe glyph until the
                                        // page supplies its own icon.
                                        label = label.child(
                                            icon("M12 2 A10 10 0 1 0 12 22 A10 10 0 1 0 12 2 M2 12 H22 M12 2 C9 6 9 18 12 22 M12 2 C15 6 15 18 12 22", 12.0, muted_dim())
                                                .key(format!("tab-favicon-placeholder-{id}")),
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
        s,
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

/// Optional bookmarks bar shown below the tab strip.
fn bookmarks_bar(s: &State) -> El {
    let entries = s.bookmarks.entries();
    if entries.is_empty() {
        return el().key("bookmarks-bar-none").h(0.0);
    }
    let mut bar = row()
        .key("bookmarks-bar")
        .w_full()
        .h(28.0)
        .fill(chrome_dark())
        .items_center()
        .px(TAB_PX)
        .gap(4.0);
    // Show at most 12 chips: when there are more, the last one becomes a "+N"
    // pill that opens the full bookmarks panel instead of dropping entries silently.
    let overflow = entries.len().saturating_sub(12);
    let shown = if overflow > 0 { 11 } else { 12 };
    for (i, bm) in entries.iter().take(shown).enumerate() {
        let url = bm.url.clone();
        bar = bar.child(
            el().key(format!("bm-bar-{i}"))
                .role("button")
                .focusable(true)
                .press_on_return()
                .press_scale(0.97)
                .cursor(rune::Cursor::Pointer)
                .radius(RADIUS_MD)
                .px(8.0)
                .py(3.0)
                .hover_fill(hover())
                .on_press(move |st: &mut State| st.navigate(&url))
                .child(
                    text(truncate_chars(&bm.title, 18))
                        .font(type_::LABEL)
                        .color(muted()),
                ),
        );
    }
    if overflow > 0 {
        bar = bar.child(
            el().key("bm-bar-more")
                .role("button")
                .label(format!("{} marcadores más", overflow + 1))
                .focusable(true)
                .press_on_return()
                .press_scale(0.97)
                .cursor(rune::Cursor::Pointer)
                .radius(RADIUS_MD)
                .px(8.0)
                .py(3.0)
                .hover_fill(hover())
                .on_press(|st: &mut State| st.toggle_bookmarks_panel())
                .child(
                    text(format!("+{}", overflow + 1))
                        .font(type_::LABEL)
                        .color(muted()),
                ),
        );
    }
    bar
}
pub fn view(s: &State, _cx: &mut Cx<State>) -> El {
    // One palette per frame: the tokens read the atomic, so the choice must land before any
    // builder asks for a colour.
    tokens::set_theme(match s.settings.theme.resolved(s.desktop_is_dark) {
        crate::state::Theme::Light => tokens::ThemeMode::Light,
        _ => tokens::ThemeMode::Dark,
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
            .opacity(if s.skip_focused { 1.0 } else { 0.01 })
            .on_focus_within_change(|st: &mut State, within: bool, _tx: &mut rune::Tx| {
                st.skip_focused = within;
            })
            .on_press_tx(|_s: &mut State, tx: &mut rune::Tx| tx.focus("page", true))
            .px(8.0)
            .py(4.0)
            .radius(6.0)
            .hover_fill(hover())
            .child(
                text("Saltar al contenido")
                    .font(type_::LABEL)
                    .color(muted()),
            ),
    );
    if !s.is_fullscreen() {
        root = root
            .child(toolbar(s))
            .child(if s.tab().loading {
                el().key("loading-bar").h(2.0).w_full().fill(accent())
            } else {
                el().key("loading-bar-idle").h(2.0).w_full()
            })
            .child(tab_strip(s))
            .child(bookmarks_bar(s));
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
