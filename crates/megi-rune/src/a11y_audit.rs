//! Accessibility audit of the shell's own chrome.
//!
//! The engine's a11y work is tested in `megi-webview`; this file checks the part the shell owns:
//! every interactive element it paints must reach the accessibility tree with a name, so a
//! screen reader announces "Recargar" instead of "botón". The tree comes from Rune's own
//! `accessibility_json`, which is what the OS bridge feeds, so the test cannot drift from what a
//! real client sees.

#[cfg(test)]
mod skeleton {
    use crate::state::State;
    use crate::view::view;
    use rune::{Cx, Env, Runtime};

    #[test]
    fn a_loading_tab_shows_placeholder_bars() {
        let mut state = State::default();
        state.tab_mut().loading = true;
        state.tab_mut().page_w = 0;
        let mut rt = Runtime::new(
            state,
            view as fn(&State, &mut Cx<State>) -> rune::El,
            (1024.0, 768.0),
            Env::new(true, 1.0),
        );
        rt.frame(0.0);
        let tree = rt.accessibility_json().to_string();
        assert!(
            tree.contains("page-skeleton"),
            "a page still loading must show the skeleton"
        );

        rt.state.tab_mut().loading = false;
        rt.frame(0.0);
        assert!(
            !rt.accessibility_json()
                .to_string()
                .contains("page-skeleton"),
            "the skeleton must leave once the load finishes"
        );
    }
}

#[cfg(test)]
mod tests {
    use rune::{Cx, Env, Runtime};
    use serde_json::Value;

    use crate::state::State;
    use crate::view::view;

    /// Roles a screen reader treats as controls: they must carry a name.
    const INTERACTIVE: [&str; 9] = [
        "button",
        "link",
        "textbox",
        "checkbox",
        "switch",
        "menuitem",
        "tab",
        "combobox",
        "searchbox",
    ];

    fn tree_of(state: State) -> Value {
        let mut runtime = Runtime::new(
            state,
            view as fn(&State, &mut Cx<State>) -> rune::El,
            (1024.0, 768.0),
            Env::new(true, 1.0),
        );
        runtime.frame(0.0);
        runtime.accessibility_json()
    }

    fn scene() -> Value {
        tree_of(State::default())
    }

    /// Walks the dump and returns `role @ key` for every unnamed control.
    fn unnamed(node: &Value, out: &mut Vec<String>) {
        if let Some(role) = node["role"].as_str()
            && INTERACTIVE.contains(&role)
            && node["name"].as_str().unwrap_or_default().trim().is_empty()
        {
            let key = node["key"].as_str().unwrap_or("(sin key)");
            out.push(format!("{role} @ {key}"));
        }
        if let Some(children) = node["children"].as_array() {
            for child in children {
                unnamed(child, out);
            }
        }
    }

    /// Fails listing every control the tree exposes without a name.
    fn assert_named(tree: &Value, where_: &str) {
        let mut missing = Vec::new();
        unnamed(tree, &mut missing);
        assert!(
            missing.is_empty(),
            "controles sin nombre accesible en {where_}: {missing:#?}"
        );
    }

    /// Collects the names of every `status` node (the polite live regions).
    fn status_names(node: &Value, out: &mut Vec<String>) {
        if node["role"].as_str() == Some("status")
            && let Some(name) = node["name"].as_str()
        {
            out.push(name.to_owned());
        }
        if let Some(children) = node["children"].as_array() {
            for child in children {
                status_names(child, out);
            }
        }
    }

    #[test]
    fn every_interactive_element_has_a_name() {
        assert_named(&scene(), "la barra de herramientas");
    }

    #[test]
    fn a_committed_page_is_announced_politely() {
        let mut state = State::default();
        state.page_announcement = Some(("Página cargada: Rust".to_owned(), u64::MAX));
        let tree = tree_of(state);
        let mut found = Vec::new();
        status_names(&tree, &mut found);
        assert!(
            found.iter().any(|name| name.starts_with("Página cargada")),
            "el anuncio de página no llega al árbol: {found:#?}"
        );
    }

    #[test]
    fn the_panels_are_named_too() {
        let mut bookmarks = State::default();
        bookmarks.toggle_bookmarks_panel();
        assert_named(&tree_of(bookmarks), "el panel de marcadores");

        let mut history = State::default();
        history.toggle_history_panel();
        assert_named(&tree_of(history), "el panel de historial");

        let mut downloads = State::default();
        downloads.toggle_downloads_panel();
        assert_named(&tree_of(downloads), "el panel de descargas");

        let mut settings = State::default();
        settings.toggle_settings_panel();
        assert_named(&tree_of(settings), "el panel de ajustes");

        let mut devtools = State::default();
        devtools.toggle_devtools();
        assert_named(&tree_of(devtools), "el panel de devtools");
    }
}

#[cfg(test)]
mod offline {
    use crate::view::content_is_offline_for_tests as is_offline;

    #[test]
    fn a_transport_failure_reads_as_offline() {
        for message in [
            "no se pudo conectar con example.com",
            "network error: connection refused",
            "DNS lookup failed for example.com",
            "operation timed out",
        ] {
            assert!(is_offline(message), "{message} must read as offline");
        }
    }

    #[test]
    fn a_page_failure_stays_a_page_failure() {
        for message in [
            "404 Not Found",
            "unsupported content type text/plain",
            "too many redirects",
        ] {
            assert!(!is_offline(message), "{message} is not a transport failure");
        }
    }
}
