//! Devtools panel: what the last render cost and what it complained about.
//!
//! Two tabs. Rendimiento lists every pipeline stage with its share of the total, plus the
//! counters the renderer already keeps (bytes, stylesheets, scripts, paint items). Consola
//! lists the warnings the renderer raised for the page on screen.
//!
//! The numbers are the engine's own `RenderTimings`/`RenderStats`, forwarded by the worker, so
//! the panel never re-measures and never disagrees with `render --json`.

use rune::tok::type_;
use rune::{Color, El, col, el, row, text};

use super::tokens::panel as panel_fill;
use super::tokens::{
    RADIUS_MD, SHADOW_MD_BLUR, SHADOW_MD_SPREAD, accent, border, hover, muted, muted_dim,
};
use crate::state::{DevToolsTab, State};

/// Widest panel, leaving the page readable next to it.
const PANEL_W: f32 = 380.0;
/// Rows shown per list before the panel stops growing.
const MAX_ROWS: usize = 14;

/// The floating devtools card, shown while the panel is open.
pub(super) fn panel(s: &State) -> El {
    let performance = s.devtools_tab == DevToolsTab::Performance;
    col()
        .key("devtools-panel")
        .pin(None, Some(8.0), Some(8.0), None)
        .w(PANEL_W)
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
                .gap(6.0)
                .child(tab_button("Rendimiento", performance, |st: &mut State| {
                    st.set_devtools_tab(DevToolsTab::Performance);
                }))
                .child(tab_button("Consola", !performance, |st: &mut State| {
                    st.set_devtools_tab(DevToolsTab::Console);
                }))
                .child(el().grow(1.0))
                .child(
                    el().key("devtools-close")
                        .role("button")
                        .focusable(true)
                        .press_on_return()
                        .size(22.0, 22.0)
                        .radius(6.0)
                        .center()
                        .hover_fill(hover())
                        .on_press(|st: &mut State| st.close_devtools())
                        .label("Cerrar")
                        .child(super::close_glyph(12.0, muted())),
                ),
        )
        .child(if performance {
            timing_rows(s)
        } else {
            warning_rows(s)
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
                .color(if selected { Color::WHITE } else { muted() }),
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
                        .color(Color::WHITE),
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

/// Renderer warnings for the page on screen.
fn warning_rows(s: &State) -> El {
    let Some(report) = s.devtools.as_ref() else {
        return empty("Sin datos: navega para ver la consola.");
    };
    if report.warnings.is_empty() && report.console_errors == 0 {
        return empty("Sin avisos.");
    }
    let mut list = col().w_full().gap(3.0);
    if report.console_errors > 0 {
        list = list.child(
            text(format!("{} error(es) de consola", report.console_errors))
                .font(type_::LABEL)
                .color(rune::oklch(0.70, 0.17, 25.0)),
        );
    }
    for warning in report.warnings.iter().take(MAX_ROWS) {
        list = list.child(
            text(warning.clone())
                .font(type_::LABEL)
                .color(muted())
                .w_full(),
        );
    }
    if report.warnings.len() > MAX_ROWS {
        list = list.child(
            text(format!("y {} más", report.warnings.len() - MAX_ROWS))
                .font(type_::LABEL)
                .color(muted_dim()),
        );
    }
    list
}

/// A one-line placeholder for the empty states.
fn empty(message: &str) -> El {
    col()
        .w_full()
        .padding(6.0)
        .child(text(message).font(type_::LABEL).color(muted_dim()).w_full())
}
