//! Page viewport, scrollbar indicator, status pill, error banner, and toast.

use megi_webview::CursorKind;
use rune::tok::type_;
use rune::{Color, El, col, el, row, text, text_input};

use super::{devtools_panel, downloads_panel, settings_panel, tokens::*, truncate_chars};
use crate::state::State;

fn error_banner(message: &str) -> El {
    row()
        .key("error-banner")
        .role("alert")
        .w_full()
        .radius(RADIUS_MD)
        .px(12.0)
        .py(8.0)
        .gap(10.0)
        .items_center()
        .fill(error_bg())
        .child(text("⚠").font(type_::LABEL).color(Color::WHITE))
        .child(
            text(truncate_chars(message, 120))
                .font(type_::LABEL)
                .color(Color::WHITE)
                .grow(1.0),
        )
        .child(
            el().key("error-retry")
                .role("button")
                .radius(6.0)
                .px(10.0)
                .py(4.0)
                .fill(hover())
                .on_press(|st: &mut State| st.reload())
                .child(text("Reintentar").font(type_::LABEL).color(Color::WHITE)),
        )
        .child(
            el().key("error-dismiss")
                .role("button")
                .size(22.0, 22.0)
                .radius(6.0)
                .center()
                .hover_fill(hover())
                .on_press(|st: &mut State| st.dismiss_error())
                .child(text("×").font(type_::LABEL).color(Color::WHITE)),
        )
}

pub(super) fn content_pane(s: &State) -> El {
    let tab = s.tab();
    let cursor = match s.hover_cursor {
        CursorKind::Pointer => rune::Cursor::Pointer,
        CursorKind::Text => rune::Cursor::Text,
        CursorKind::Default => {
            if s.hover_link {
                rune::Cursor::Pointer
            } else {
                rune::Cursor::Default
            }
        }
    };
    let mut page = el()
        .key("page")
        .focusable(true)
        .w_full()
        .grow(1.0)
        .radius(8.0)
        .pixels_fit(&tab.page, rune::SurfaceFit::Fit)
        .cursor(cursor)
        .min_h(0.0)
        .on_layout(|st: &mut State, r: [f32; 4]| st.on_page_layout(r))
        .on_wheel(|st: &mut State, w: rune::WheelEvent, _tx| st.scroll_by(-w.dy))
        .on_pointer_move_local(|st: &mut State, p: rune::PointerEvent, _tx| {
            st.update_hover_local(p.x, p.y);
        })
        .on_hover_change(|st: &mut State, inside: bool, _tx| {
            if !inside {
                st.clear_hover();
            }
        })
        .on_secondary_press_local(|st: &mut State, p: rune::PointerEvent, _tx| {
            if let Some(url) = st.link_at_local(p.x, p.y) {
                st.open_context_menu(&url, p.window_x, p.window_y);
            } else {
                st.close_context_menu();
            }
        })
        .on_any_press(
            |st: &mut State, btn, p: rune::PointerEvent, tx: &mut rune::Tx| {
                if btn == rune::PointerButton::Secondary || st.has_any_menu_open() {
                    return;
                }
                // `on_any_press` is a window-wide observer: presses on the chrome reach
                // this handler with page-local coordinates outside the page. Ignore them
                // so clicking the URL bar keeps its focus (#ui-functional).
                let (w, h) = (st.tab().page_w as f32, st.tab().page_h as f32);
                if p.x < 0.0 || p.y < 0.0 || p.x >= w || p.y >= h {
                    return;
                }
                tx.focus("page", false);
                let new_tab = btn == rune::PointerButton::Middle
                    || (btn == rune::PointerButton::Primary && tx.mods().primary());
                st.click_page_local(p.x, p.y, new_tab, tx.clock());
            },
        );

    // History panel (plan 2.4): search field plus the newest visits that match.
    if s.history_open {
        let hits = s.history.search(&s.history_query);
        let mut list = col()
            .key("history-panel")
            .pin(None, Some(8.0), Some(8.0), None)
            .w(360.0)
            .radius(RADIUS_MD)
            .padding(8.0)
            .gap(4.0)
            .fill(panel())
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
                        text("Historial")
                            .font(type_::LABEL)
                            .color(muted())
                            .grow(1.0),
                    )
                    .child(
                        el().key("history-clear")
                            .role("button")
                            .radius(6.0)
                            .px(8.0)
                            .py(3.0)
                            .hover_fill(hover())
                            .on_press(|st: &mut State| st.clear_history())
                            .child(text("Limpiar").font(type_::LABEL).color(muted())),
                    )
                    .child(
                        el().key("history-close")
                            .role("button")
                            .size(22.0, 22.0)
                            .radius(6.0)
                            .center()
                            .hover_fill(hover())
                            .on_press(|st: &mut State| st.close_history_panel())
                            .child(text("×").font(type_::LABEL).color(muted())),
                    ),
            )
            .child(
                text_input(&s.history_edit, type_::BODY)
                    .key("history-input")
                    .single_line()
                    .w_full()
                    .color(Color::WHITE)
                    .on_edit(|st: &mut State| &mut st.history_edit),
            );
        if hits.is_empty() {
            list = list.child(
                text("Sin visitas que coincidan.")
                    .font(type_::LABEL)
                    .color(muted_dim()),
            );
        }
        for (index, visit) in hits.iter().take(12).enumerate() {
            list = list.child(
                col()
                    .key(format!("history-{index}"))
                    .w_full()
                    .gap(1.0)
                    .radius(6.0)
                    .px(6.0)
                    .py(4.0)
                    .hover_fill(hover())
                    .on_press(move |st: &mut State| st.open_history_entry(index))
                    .child(
                        text(truncate_chars(&visit.title, 42))
                            .font(type_::LABEL)
                            .color(Color::WHITE),
                    )
                    .child(
                        text(truncate_chars(&visit.url, 50))
                            .font(type_::LABEL)
                            .color(muted_dim()),
                    ),
            );
        }
        page = page.child(list);
    }

    // Bookmarks panel (plan 2.5): a floating list over the page, dismissed by its
    // own close button or by following an entry.
    if s.bookmarks_open {
        let mut list = col()
            .key("bookmarks-panel")
            .pin(None, Some(8.0), Some(8.0), None)
            .w(320.0)
            .radius(RADIUS_MD)
            .padding(8.0)
            .gap(4.0)
            .fill(panel())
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
                        text("Marcadores")
                            .font(type_::LABEL)
                            .color(muted())
                            .grow(1.0),
                    )
                    .child(
                        el().key("bookmarks-close")
                            .role("button")
                            .size(22.0, 22.0)
                            .radius(6.0)
                            .center()
                            .hover_fill(hover())
                            .on_press(|st: &mut State| st.close_bookmarks_panel())
                            .child(text("×").font(type_::LABEL).color(muted())),
                    ),
            );
        if s.bookmarks.entries().is_empty() {
            list = list.child(
                text("Sin marcadores todavía: usa la estrella.")
                    .font(type_::LABEL)
                    .color(muted_dim()),
            );
        }
        for (index, entry) in s.bookmarks.entries().iter().enumerate() {
            list = list.child(
                row()
                    .key(format!("bookmark-{index}"))
                    .w_full()
                    .items_center()
                    .gap(6.0)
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
                            .child(
                                text(truncate_chars(&entry.title, 38))
                                    .font(type_::LABEL)
                                    .color(Color::WHITE),
                            )
                            .child(
                                text(truncate_chars(&entry.url, 44))
                                    .font(type_::LABEL)
                                    .color(muted_dim()),
                            ),
                    )
                    .child(
                        el().key(format!("bookmark-remove-{index}"))
                            .role("button")
                            .size(20.0, 20.0)
                            .radius(5.0)
                            .center()
                            .hover_fill(hover())
                            .on_press(move |st: &mut State| st.forget_bookmark(index))
                            .child(text("×").font(type_::LABEL).color(muted())),
                    ),
            );
        }
        page = page.child(list);
    }

    // Downloads panel (plan 2.3): the files the shell has written, newest first.
    if s.downloads_open {
        page = page.child(downloads_panel::panel(s));
    }

    // Settings panel (plan 2.6): every switch saves as it flips.
    if s.settings_open {
        page = page.child(settings_panel::panel(s));
    }

    // Devtools panel (plan 2.7): the timings and warnings of the frame on screen.
    if s.devtools_open {
        page = page.child(devtools_panel::panel(s));
    }

    // Loading indicator (plan 1.6): a 2px bar across the top of the page while the
    // worker renders. Static rather than animated, so it needs no reduced-motion
    // branch and never steals attention from the content.
    if s.tab().loading && s.settings.show_loading_bar {
        page = page.child(
            el().key("loading-bar")
                .pin(Some(0.0), Some(0.0), Some(0.0), None)
                .h(LOADING_BAR_H)
                .fill(accent()),
        );
    }

    // Find-in-page highlights: pinned over the page at the same scale it is
    // drawn with, so they line up without touching the rendered pixels.
    if s.find_bar_open && !s.find_matches.is_empty() {
        for (index, hit) in s.find_matches.iter().enumerate() {
            let Some(rect) = s.css_rect(*hit) else {
                continue;
            };
            let current = index == s.find_active;
            page = page.child(
                el().key(format!("find-hit-{index}"))
                    .pin(Some(rect[0]), Some(rect[1]), None, None)
                    .size(rect[2], rect[3])
                    .fill(if current {
                        rune::oklcha(0.85, 0.18, 90.0, 0.55)
                    } else {
                        rune::oklcha(0.9, 0.16, 95.0, 0.28)
                    }),
            );
        }
    }

    let mut stage = row()
        .key("page-stage")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .child(page);
    if let Some((thumb_y, thumb_h)) = s.scrollbar_metrics() {
        // Pinned so the bar never takes width away from the page.
        stage = stage.child(
            col()
                .key("scrollbar")
                .pin(None, Some(0.0), Some(0.0), Some(0.0))
                .w(6.0)
                .radius(3.0)
                .fill(scrollbar_track())
                .child(el().h(thumb_y))
                .child(
                    el().key("scrollbar-thumb")
                        .w(6.0)
                        .h(thumb_h)
                        .radius(3.0)
                        .fill(scrollbar_thumb()),
                ),
        );
    }

    let mut pane = col()
        .key("content")
        .grow(1.0)
        .min_w(0.0)
        .min_h(0.0)
        .fill(page_bg())
        .padding(8.0)
        .gap(6.0);

    // Find-in-page bar overlay.
    if s.find_bar_open {
        pane = pane.child(
            row()
                .key("find-bar")
                .w_full()
                .h(36.0)
                .radius(8.0)
                .fill(panel())
                .border(1.0, border())
                .items_center()
                .px(10.0)
                .gap(8.0)
                .child(text("Buscar:").font(type_::LABEL).color(muted()))
                .child(
                    text_input(&s.find_edit, type_::BODY)
                        .key("find-input")
                        .single_line()
                        .grow(1.0)
                        .color(Color::WHITE)
                        .on_edit(|st: &mut State| &mut st.find_edit),
                )
                .child(
                    text(find_counter(s))
                        .key("find-counter")
                        .font(type_::LABEL)
                        .color(muted()),
                )
                .child(
                    el().key("find-prev")
                        .role("button")
                        .size(24.0, 24.0)
                        .radius(4.0)
                        .center()
                        .hover_fill(hover())
                        .on_press(|st: &mut State| st.step_find(-1))
                        .child(text("↑").font(type_::LABEL).color(muted())),
                )
                .child(
                    el().key("find-next")
                        .role("button")
                        .size(24.0, 24.0)
                        .radius(4.0)
                        .center()
                        .hover_fill(hover())
                        .on_press(|st: &mut State| st.step_find(1))
                        .child(text("↓").font(type_::LABEL).color(muted())),
                )
                .child(
                    el().key("find-close")
                        .role("button")
                        .size(24.0, 24.0)
                        .radius(4.0)
                        .center()
                        .hover_fill(hover())
                        .on_press(|st: &mut State| st.close_find_bar())
                        .child(text("×").font(type_::LABEL).color(muted())),
                ),
        );
    }

    pane = pane.child(stage);

    if let Some(err) = &s.tab().nav_error {
        pane = pane.child(error_banner(err));
    }

    // Status pill and toast float over the page: as in-flow siblings they would
    // shrink it on every hover/notification and shift the pointer mapping.
    let mut overlay = row()
        .key("page-overlay")
        .pin(Some(0.0), None, Some(0.0), Some(0.0))
        .gap(8.0)
        .items_end()
        .justify_between();
    let mut has_overlay = false;
    if let Some(url) = &s.hover_url {
        has_overlay = true;
        overlay = overlay.child(
            el().key("status-pill")
                .role("status")
                .radius(6.0)
                .px(10.0)
                .py(4.0)
                .max_w((s.viewport_w - 40.0).max(80.0))
                .fill(panel())
                .child(
                    text(truncate_chars(url, 80))
                        .font(type_::LABEL)
                        .color(muted())
                        .truncate(),
                ),
        );
    }
    if let Some((message, _)) = &s.toast {
        has_overlay = true;
        overlay = overlay.child(
            el().key("toast")
                .role("status")
                .radius(8.0)
                .px(12.0)
                .py(8.0)
                .max_w((s.viewport_w - 40.0).max(80.0))
                .fill(accent())
                .child(
                    text(message)
                        .font(type_::LABEL)
                        .color(Color::WHITE)
                        .truncate(),
                ),
        );
    }
    if has_overlay {
        pane = pane.child(overlay);
    }
    pane
}

/// "n de m" for the find bar, or an empty label when nothing matched.
fn find_counter(s: &State) -> String {
    if s.find_query.trim().is_empty() {
        return String::new();
    }
    if s.find_matches.is_empty() {
        return "sin resultados".to_owned();
    }
    format!("{} de {}", s.find_active + 1, s.find_matches.len())
}
