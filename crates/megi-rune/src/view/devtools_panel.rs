//! Devtools panel: what the last render cost and what it complained about.
//!
//! Three tabs. Rendimiento lists every pipeline stage with its share of the total, plus the
//! counters the renderer already keeps (bytes, stylesheets, scripts, paint items). Red lists the
//! loader's request observations. Consola lists the warnings the renderer raised for the page.
//!
//! The numbers are the engine's own `RenderTimings`/`RenderStats`, forwarded by the worker, so
//! the panel never re-measures and never disagrees with `render --json`.

use rune::tok::type_;
use rune::{Color, El, col, el, row, text};

use super::tokens::panel as panel_fill;
use super::tokens::{
    RADIUS_MD, SHADOW_MD_BLUR, SHADOW_MD_SPREAD, accent, border, foreground, hover, muted, muted_dim,
    panel_shadow,
};
use super::truncate_chars;
use crate::state::{DevToolsTab, State};

/// Widest panel, leaving the page readable next to it.
const PANEL_W: f32 = 380.0;
/// Rows shown per list before the panel stops growing.
const MAX_ROWS: usize = 14;

/// The floating devtools card, shown while the panel is open.
pub(super) fn panel(s: &State) -> El {
    let tab = s.devtools_tab;
    col()
        .key("devtools-panel")
        .pin(None, Some(8.0), Some(8.0), None)
        .w(PANEL_W)
        .radius(RADIUS_MD)
        .padding(8.0)
        .gap(4.0)
        .fill(panel_fill())
        .border(1.0, border())
        .shadow(SHADOW_MD_BLUR, SHADOW_MD_SPREAD, panel_shadow())
        .child(
            row()
                .w_full()
                .items_center()
                .gap(6.0)
                .child(tab_button(
                    "Rend.",
                    tab == DevToolsTab::Performance,
                    |st: &mut State| st.set_devtools_tab(DevToolsTab::Performance),
                ))
                .child(tab_button(
                    "DOM",
                    tab == DevToolsTab::Elements,
                    |st: &mut State| {
                        st.set_devtools_tab(DevToolsTab::Elements);
                    },
                ))
                .child(tab_button(
                    "Red",
                    tab == DevToolsTab::Network,
                    |st: &mut State| {
                        st.set_devtools_tab(DevToolsTab::Network);
                    },
                ))
                .child(tab_button(
                    "App",
                    tab == DevToolsTab::Application,
                    |st: &mut State| {
                        st.set_devtools_tab(DevToolsTab::Application);
                    },
                ))
                .child(tab_button(
                    "Consola",
                    tab == DevToolsTab::Console,
                    |st: &mut State| {
                        st.set_devtools_tab(DevToolsTab::Console);
                    },
                ))
                .child(el().grow(1.0))
                .child(
                    el().key("devtools-close")
                        .role("button")
                        .focusable(true)
                        .press_on_return()
                        .size(24.0, 24.0)
                        .radius(6.0)
                        .center()
                        .hover_fill(hover())
                        .on_press(|st: &mut State| st.close_devtools())
                        .label("Cerrar")
                        .child(super::close_glyph(12.0, muted())),
                ),
        )
        .child(match tab {
            DevToolsTab::Performance => timing_rows(s),
            DevToolsTab::Elements => element_rows(s),
            DevToolsTab::Network => network_rows(s),
            DevToolsTab::Application => application_rows(s),
            DevToolsTab::Console => warning_rows(s),
        })
}

/// One tab header.
fn tab_button(label: &str, selected: bool, press: fn(&mut State)) -> El {
    el().role("button")
        .focusable(true)
        .press_on_return()
        .radius(6.0)
        .px(8.0)
        .py(3.0)
        .fill(if selected {
            hover()
        } else {
            Color::TRANSPARENT
        })
        .on_press(press)
        .child(
            text(label)
                .font(type_::LABEL)
                .color(if selected { foreground() } else { muted() }),
        )
}

/// Pipeline stages and counters.
fn timing_rows(s: &State) -> El {
    let Some(report) = s.devtools.as_ref() else {
        return empty("Sin datos: navega para medir una página.");
    };
    let total: u64 = report.timings.iter().map(|(_, micros)| micros).sum();
    let mut list = col().w_full().gap(2.0);
    for (label, micros) in report.timings.iter().take(MAX_ROWS) {
        if *micros == 0 {
            continue;
        }
        let share = if total == 0 {
            0.0
        } else {
            (*micros as f32 / total as f32) * 100.0
        };
        list = list.child(
            row()
                .w_full()
                .items_center()
                .gap(8.0)
                .child(text(*label).font(type_::LABEL).color(muted()).grow(1.0))
                .child(
                    text(format!("{:.1} ms", *micros as f32 / 1000.0))
                        .font(type_::LABEL)
                        .color(foreground()),
                )
                .child(
                    text(format!("{share:.0} %"))
                        .font(type_::LABEL)
                        .color(muted_dim()),
                ),
        );
    }
    list.child(
        text(format!(
            "{} ítems de pintado · {} peticiones · {} hojas · {} scripts · doc {:.1} KB · CSS {:.1} KB",
            report.display_items,
            report.requests,
            report.external_stylesheets,
            report.scripts_executed,
            report.document_bytes as f32 / 1024.0,
            report.css_bytes as f32 / 1024.0
        ))
        .font(type_::LABEL)
        .color(muted_dim()),
    )
    .child(
        text(format!("total {:.1} ms", total as f32 / 1000.0))
            .font(type_::LABEL)
            .color(accent()),
    )
}

/// Live DOM outline; hovering a row outlines its painted box on the page.
fn element_rows(s: &State) -> El {
    let nodes = &s.tab().dom;
    if nodes.is_empty() {
        return empty("Sin DOM: navega a una página.");
    }
    let mut list = col().w_full().gap(1.0);
    for node in nodes.iter().take(MAX_ROWS * 2) {
        let id = node.id;
        let label = if node.label.is_empty() {
            node.tag.clone()
        } else {
            format!("{} · {}", node.tag, truncate_chars(&node.label, 30))
        };
        list = list.child(
            el().key(format!("dom-node-{id}"))
                .role("treeitem")
                .focusable(true)
                .press_on_return()
                .h(18.0)
                .pl((node.depth as f32) * 8.0)
                .pr(4.0)
                .radius(4.0)
                .hover_fill(hover())
                .on_hover_change(move |st: &mut State, hovered: bool, _tx: &mut rune::Tx| {
                    if hovered {
                        st.highlight_node = Some(id);
                    } else if st.highlight_node == Some(id) {
                        st.highlight_node = None;
                    }
                })
                .on_press(move |st: &mut State| st.highlight_node = Some(id))
                .child(
                    text(label)
                        .font(type_::LABEL)
                        .color(if node.rect.is_some() {
                            foreground()
                        } else {
                            muted_dim()
                        })
                        .truncate(),
                ),
        );
    }
    if nodes.len() > MAX_ROWS * 2 {
        list = list.child(
            text(format!("y {} nodos más", nodes.len() - MAX_ROWS * 2))
                .font(type_::LABEL)
                .color(muted_dim()),
        );
    }
    list
}

/// Document, engine and storage facts for the current tab.
fn application_rows(s: &State) -> El {
    let tab = s.tab();
    let report = s.devtools.as_ref();
    let mut list = col().w_full().gap(3.0);
    list = list.child(info_row("URL", tab.loaded_url.clone()));
    list = list.child(info_row("Título", tab.title.clone()));
    list = list.child(info_row(
        "Viewport",
        format!("{} × {}", tab.page_w, tab.page_h),
    ));
    list = list.child(info_row(
        "Documento",
        format!("{} × {}", tab.content_w, tab.content_h),
    ));
    if let Some(timeline) = &tab.timeline {
        list = list.child(info_row(
            "Primer frame",
            timeline
                .at(megi_webview::NavigationMark::FirstFrame)
                .map_or("pendiente".to_owned(), |at| {
                    format!("{} ms", at.as_millis())
                }),
        ));
        list = list.child(info_row(
            "Página completa",
            timeline
                .at(megi_webview::NavigationMark::FullPageReady)
                .map_or("pendiente".to_owned(), |at| {
                    format!("{} ms", at.as_millis())
                }),
        ));
        list = list.child(info_row(
            "Total navegación",
            format!("{} ms", timeline.total().as_millis()),
        ));
    }
    if let Some(report) = report {
        list = list.child(info_row(
            "Doc bytes",
            format!("{} B", report.document_bytes),
        ));
        list = list.child(info_row(
            "CSS",
            format!(
                "{} B · {} hojas",
                report.css_bytes, report.external_stylesheets
            ),
        ));
        list = list.child(info_row("Scripts", report.scripts_executed.to_string()));
        list = list.child(info_row("Peticiones", report.requests.to_string()));
        list = list.child(info_row(
            "Pintado",
            format!("{} ítems", report.display_items),
        ));
        list = list.child(info_row(
            "RSS pico",
            format!(
                "{:.1} MiB",
                report.peak_rss_bytes as f64 / (1024.0 * 1024.0)
            ),
        ));
    }
    list = list.child(info_row("Descargas", s.downloads_dir.display().to_string()));
    list = list.child(info_row("Ajustes", s.settings_path.display().to_string()));
    list
}

fn info_row(label: &'static str, value: String) -> El {
    row()
        .w_full()
        .items_center()
        .gap(8.0)
        .child(text(label).font(type_::LABEL).color(muted()).grow(1.0))
        .child(
            text(truncate_chars(&value, 44))
                .font(type_::LABEL)
                .color(foreground()),
        )
}

/// Loader requests for the committed page, with status, size and duration.
fn network_rows(s: &State) -> El {
    let Some(report) = s.devtools.as_ref() else {
        return empty("Sin datos: navega para ver la red.");
    };
    if report.network.is_empty() {
        return empty("Sin peticiones registradas.");
    }
    let mut list = col().w_full().gap(3.0);
    for (index, event) in report.network.iter().rev().take(MAX_ROWS).enumerate() {
        let status = if let Some(error) = &event.error {
            format!("error · {}", truncate_chars(error, 20))
        } else if event.status == 0 {
            "sin estado".to_owned()
        } else {
            format!("{} · {:.1} ms", event.status, event.duration_ms)
        };
        list = list.child(
            col()
                .key(format!("devtools-network-{index}"))
                .w_full()
                .gap(1.0)
                .child(
                    row()
                        .w_full()
                        .items_center()
                        .gap(6.0)
                        .child(
                            text(event.method.clone())
                                .font(type_::LABEL)
                                .color(accent()),
                        )
                        .child(
                            text(truncate_chars(&event.url, 44))
                                .font(type_::LABEL)
                                .color(foreground())
                                .grow(1.0)
                                .truncate(),
                        )
                        .child(text(status).font(type_::LABEL).color(muted_dim())),
                )
                .child(
                    text(format!(
                        "{} · {:.1} KB{}",
                        event.content_type,
                        event.bytes as f32 / 1024.0,
                        if event.from_cache { " · caché" } else { "" }
                    ))
                    .font(type_::LABEL)
                    .color(muted_dim())
                    .w_full()
                    .truncate(),
                ),
        );
    }
    list
}

/// Renderer warnings and console errors, grouped by level.
fn warning_rows(s: &State) -> El {
    let Some(report) = s.devtools.as_ref() else {
        return empty("Sin datos: navega para ver la consola.");
    };
    let mut list = col().w_full().gap(3.0);
    if report.console_errors > 0 {
        list = list.child(
            row()
                .key("console-errors")
                .w_full()
                .items_center()
                .gap(6.0)
                .child(text("ERROR").font(type_::LABEL).color(error_color()))
                .child(
                    text(format!("{} error(es) de consola", report.console_errors))
                        .font(type_::LABEL)
                        .color(muted()),
                ),
        );
    }
    for (index, (level, message)) in report.console.iter().rev().take(MAX_ROWS).enumerate() {
        let (label, color) = match level.to_ascii_lowercase().as_str() {
            "error" => ("ERROR", error_color()),
            "warn" | "warning" => ("WARN", rune::oklch(0.78, 0.16, 75.0)),
            "info" => ("INFO", accent()),
            _ => ("LOG", muted()),
        };
        list = list.child(
            row()
                .key(format!("console-msg-{index}"))
                .w_full()
                .items_start()
                .gap(6.0)
                .child(text(label).font(type_::LABEL).color(color))
                .child(
                    text(message.clone())
                        .font(type_::LABEL)
                        .color(muted())
                        .grow(1.0),
                ),
        );
    }
    for (index, warning) in report.warnings.iter().take(MAX_ROWS).enumerate() {
        let lower = warning.to_lowercase();
        let (level, color) = if lower.contains("error") {
            ("ERROR", error_color())
        } else if lower.contains("warn") {
            ("WARN", rune::oklch(0.78, 0.16, 75.0))
        } else {
            ("LOG", muted())
        };
        list = list.child(
            row()
                .key(format!("console-{index}"))
                .w_full()
                .items_start()
                .gap(6.0)
                .child(text(level).font(type_::LABEL).color(color))
                .child(
                    text(warning.clone())
                        .font(type_::LABEL)
                        .color(muted())
                        .grow(1.0),
                ),
        );
    }
    if report.warnings.len() > MAX_ROWS {
        list = list.child(
            text(format!("y {} más", report.warnings.len() - MAX_ROWS))
                .font(type_::LABEL)
                .color(muted_dim()),
        );
    }
    for (index, (raw_level, message)) in report.console.iter().take(MAX_ROWS).enumerate() {
        let lower = raw_level.to_ascii_lowercase();
        let (badge, color) = match lower.as_str() {
            "error" => ("ERROR", error_color()),
            "warn" => ("WARN", rune::oklch(0.78, 0.16, 75.0)),
            "info" => ("INFO", accent()),
            _ => ("LOG", muted()),
        };
        list = list.child(
            row()
                .key(format!("console-msg-{index}"))
                .w_full()
                .items_start()
                .gap(6.0)
                .child(text(badge).font(type_::LABEL).color(color))
                .child(
                    text(message.clone())
                        .font(type_::LABEL)
                        .color(foreground())
                        .grow(1.0),
                ),
        );
    }
    list.child(
        row()
            .key("console-info")
            .w_full()
            .items_center()
            .gap(6.0)
            .child(text("INFO").font(type_::LABEL).color(accent()))
            .child(
                text(format!(
                    "{} ítems de pintado · {} peticiones · {} scripts",
                    report.display_items, report.requests, report.scripts_executed
                ))
                .font(type_::LABEL)
                .color(muted_dim()),
            ),
    )
}

fn error_color() -> Color {
    rune::oklch(0.70, 0.17, 25.0)
}

/// A one-line placeholder for the empty states.
fn empty(message: &str) -> El {
    col()
        .w_full()
        .padding(6.0)
        .child(text(message).font(type_::LABEL).color(muted_dim()).w_full())
}
