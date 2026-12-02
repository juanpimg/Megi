#[cfg(test)]
mod tests {
    use rune::{Cx, Env, Runtime};
    use serde_json::Value;

    use crate::state::State;
    use crate::view::view;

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

    fn assert_named(tree: &Value, where_: &str) {
        let mut missing = Vec::new();
        unnamed(tree, &mut missing);
        assert!(
            missing.is_empty(),
            "controles sin nombre accesible en {where_}: {missing:#?}"
        );
    }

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

        let mut help = State::default();
        help.toggle_help_panel();
        assert_named(&tree_of(help), "la ayuda de atajos");
    }
}
