//! Keyboard-shortcut reference overlay.

use rune::tok::type_;
use rune::{El, col, el, row, text};

use super::tokens::panel as panel_fill;
use super::tokens::{
    RADIUS_MD, SHADOW_MD_BLUR, SHADOW_MD_SPREAD, accent, border, foreground, hover, muted,
    muted_dim,
};

/// `(shortcut, action)` pairs shown in the reference.
const ROWS: &[(&str, &str)] = &[
    ("Ctrl+T", "Nueva pestaña"),
    ("Ctrl+N", "Nueva ventana"),
    ("Ctrl+W", "Cerrar pestaña"),
    ("Ctrl+Shift+T", "Reabrir cerrada"),
    ("Ctrl+Tab", "Siguiente pestaña"),
    ("Ctrl+1…9", "Pestaña por posición"),
    ("Ctrl+L", "Enfocar la dirección"),
    ("Ctrl+R / F5", "Recargar"),
    ("Alt+← / →", "Atrás / adelante"),
    ("Ctrl+F", "Buscar en la página"),
    ("Ctrl+D", "Guardar / quitar marcador"),
    ("Ctrl+Shift+O", "Panel de marcadores"),
    ("Ctrl+H", "Historial"),
    ("Ctrl+J", "Descargas"),
    ("Ctrl+,", "Ajustes"),
    ("Ctrl++ / -", "Zoom"),
    ("Ctrl+0", "Zoom al 100 %"),
    ("Ctrl+U", "Ver código fuente"),
    ("Ctrl+Shift+I", "DevTools"),
    ("F11", "Pantalla completa"),
    ("Ctrl+?", "Esta ayuda"),
    ("Esc", "Cerrar menú o panel"),
];

/// The floating shortcut card, shown while the reference is open.
pub(super) fn panel(_s: &crate::state::State) -> El {
    let mut list = col()
        .key("help-panel")
        .pin(None, Some(8.0), Some(8.0), None)
        .w(360.0)
        .radius(RADIUS_MD)
        .padding(10.0)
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
                    text("Atajos de teclado")
                        .font(type_::LABEL)
                        .color(muted())
                        .grow(1.0),
                )
                .child(
                    el().key("help-close")
                        .role("button")
                        .size(24.0, 24.0)
                        .radius(6.0)
                        .center()
                        .hover_fill(hover())
                        .on_press(|st: &mut crate::state::State| st.close_help_panel())
                        .child(text("×").font(type_::LABEL).color(muted())),
                ),
        );
    for (shortcut, action) in ROWS {
        list = list.child(
            row()
                .w_full()
                .items_center()
                .gap(8.0)
                .child(text(*shortcut).font(type_::LABEL).color(accent()).w(130.0))
                .child(
                    text(*action)
                        .font(type_::LABEL)
                        .color(foreground())
                        .grow(1.0),
                ),
        );
    }
    list.child(
        text("También puedes abrirla desde el menú de la app.")
            .font(type_::LABEL)
            .color(muted_dim())
            .w_full(),
    )
}
