use std::env;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Locale {
    En,

    Es,
}

impl Locale {
    pub fn current() -> Self {
        for key in ["MEGI_LANG", "LANG", "LC_MESSAGES"] {
            let Ok(value) = env::var(key) else {
                continue;
            };
            let value = value.trim().to_ascii_lowercase();
            if value.starts_with("en") {
                return Self::En;
            }
            if value.starts_with("es") {
                return Self::Es;
            }
        }
        Self::Es
    }

    pub fn html_lang(self) -> &'static str {
        match self {
            Self::En => "en",
            Self::Es => "es",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Strings {
    pub error_loading: &'static str,
    pub error_code: &'static str,
    pub retry: &'static str,
    pub press_r: &'static str,
    /// `press_r` with the `R` key wrapped in `<code>` for the generated HTML.
    pub press_r_html: &'static str,
    pub history: &'static str,
    pub no_history: &'static str,
    pub title_column: &'static str,
    pub url_column: &'static str,
    pub read_from: &'static str,
    pub index_of: &'static str,
    pub name: &'static str,
    pub kind: &'static str,
    pub size: &'static str,
    pub directory: &'static str,
    pub file: &'static str,
    pub truncated: &'static str,

    pub no_history_menu: &'static str,

    pub new_tab: &'static str,

    pub workspace: &'static str,

    pub open_link_in_new_tab: &'static str,
    pub copy_link_address: &'static str,
    pub save_image: &'static str,
    pub copy_image_unsupported: &'static str,
    pub reload: &'static str,
    pub save_page_as_png: &'static str,
    pub save_page_as_html: &'static str,
    pub save_page_resources: &'static str,

    pub capped_marker: &'static str,

    pub warning: &'static str,

    pub warnings: &'static str,

    pub script_error: &'static str,

    pub script_errors: &'static str,

    pub about_snapshot_note: &'static str,

    pub about_not_available: &'static str,

    pub settings: &'static str,
    pub settings_zen_features: &'static str,
    pub settings_diagnostics: &'static str,

    pub settings_vertical_rail: &'static str,
    pub settings_compact_mode: &'static str,
    pub settings_reduced_motion: &'static str,

    pub settings_toggle_note: &'static str,
}

pub fn strings(locale: Locale) -> Strings {
    match locale {
        Locale::En => Strings {
            error_loading: "Error loading page",
            error_code: "Error code",
            retry: "Retry",
            press_r: "Press R to retry.",
            press_r_html: "Press <code>R</code> to retry.",
            history: "History",
            no_history: "No history yet. Navigate to some pages first.",
            title_column: "Title",
            url_column: "URL",
            read_from: "Read from",
            index_of: "Index of",
            name: "Name",
            kind: "Type",
            size: "Size",
            directory: "Directory",
            file: "File",
            truncated: "listing truncated",
            no_history_menu: "No history yet",
            new_tab: "New Tab",
            workspace: "Workspace",
            open_link_in_new_tab: "Open link in new tab",
            copy_link_address: "Copy link address",
            save_image: "Save image",
            copy_image_unsupported: "Copy image (not supported)",
            reload: "Reload",
            save_page_as_png: "Save page as PNG",
            save_page_as_html: "Save page as HTML",
            save_page_resources: "Download page resources",
            capped_marker: " [clipped]",
            warning: "warning",
            warnings: "warnings",
            script_error: "script error",
            script_errors: "script errors",
            about_snapshot_note: "generated snapshot, not a live measurement",
            about_not_available: "not available in this build",
            settings: "Settings",
            settings_zen_features: "Zen features",
            settings_diagnostics: "Diagnostics pages",
            settings_vertical_rail: "Vertical rail",
            settings_compact_mode: "Compact mode",
            settings_reduced_motion: "Reduced motion",
            settings_toggle_note: "These switches change the window state immediately.",
        },
        Locale::Es => Strings {
            error_loading: "Error al cargar la página",
            error_code: "Código de error",
            retry: "Reintentar",
            press_r: "Pulsa R para reintentar.",
            press_r_html: "Pulsa <code>R</code> para reintentar.",
            history: "Historial",
            no_history: "Aún no hay historial. Navega a algunas páginas primero.",
            title_column: "Título",
            url_column: "URL",
            read_from: "Leído desde",
            index_of: "Índice de",
            name: "Nombre",
            kind: "Tipo",
            size: "Tamaño",
            directory: "Directorio",
            file: "Archivo",
            truncated: "listado truncado",
            no_history_menu: "Aún no hay historial",
            new_tab: "Nueva pestaña",
            workspace: "Espacio de trabajo",
            open_link_in_new_tab: "Abrir enlace en una pestaña nueva",
            copy_link_address: "Copiar dirección del enlace",
            save_image: "Guardar imagen",
            copy_image_unsupported: "Copiar imagen (no disponible)",
            reload: "Recargar",
            save_page_as_png: "Guardar página como PNG",
            save_page_as_html: "Guardar página como HTML",
            save_page_resources: "Descargar recursos de la página",
            capped_marker: " [recortado]",
            warning: "aviso",
            warnings: "avisos",
            script_error: "error de script",
            script_errors: "errores de script",
            about_snapshot_note: "instantánea generada, no medición en vivo",
            about_not_available: "no disponible en esta compilación",
            settings: "Ajustes",
            settings_zen_features: "Funciones Zen",
            settings_diagnostics: "Páginas de diagnóstico",
            settings_vertical_rail: "Rail vertical",
            settings_compact_mode: "Modo compacto",
            settings_reduced_motion: "Movimiento reducido",
            settings_toggle_note: "Estos interruptores cambian el estado de la ventana de inmediato.",
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn both_locales_cover_every_string() {
        for locale in [Locale::En, Locale::Es] {
            let s = strings(locale);
            for value in [
                s.error_loading,
                s.error_code,
                s.retry,
                s.press_r,
                s.press_r_html,
                s.history,
                s.no_history,
                s.title_column,
                s.url_column,
                s.read_from,
                s.index_of,
                s.name,
                s.kind,
                s.size,
                s.directory,
                s.file,
                s.truncated,
                s.no_history_menu,
                s.new_tab,
                s.workspace,
                s.open_link_in_new_tab,
                s.copy_link_address,
                s.save_image,
                s.copy_image_unsupported,
                s.reload,
                s.save_page_as_png,
                s.save_page_as_html,
                s.save_page_resources,
                s.capped_marker,
                s.warning,
                s.warnings,
                s.script_error,
                s.script_errors,
                s.about_snapshot_note,
                s.about_not_available,
                s.settings,
                s.settings_zen_features,
                s.settings_diagnostics,
                s.settings_vertical_rail,
                s.settings_compact_mode,
                s.settings_reduced_motion,
                s.settings_toggle_note,
            ] {
                assert!(!value.is_empty(), "{locale:?} has an empty string");
            }
        }
    }

    #[test]
    fn locale_matches_html_lang() {
        assert_eq!(Locale::En.html_lang(), "en");
        assert_eq!(Locale::Es.html_lang(), "es");
    }
}
