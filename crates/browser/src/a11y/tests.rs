use super::*;

fn doc(html: &str) -> Document {
    megi_webview::html::parse_document(html, true)
}

#[test]
fn roles_cover_explicit_and_implicit_tags() {
    let document = doc(
        "<button>Go</button><input type=checkbox><a href=/x>link</a><div role=alert>w</div><select multiple><option>a</option></select>",
    );
    let body = document.body().expect("body");
    let roles: Vec<String> = document
        .descendants(body)
        .filter_map(|node| role(&document, node))
        .collect();
    assert!(roles.iter().any(|r| r == "button"), "{roles:?}");
    assert!(roles.iter().any(|r| r == "checkbox"));
    assert!(roles.iter().any(|r| r == "link"));
    assert!(roles.iter().any(|r| r == "alert"));
    assert!(roles.iter().any(|r| r == "listbox"));
}

#[test]
fn names_hidden_and_disabled_states() {
    let document = doc(
        "<button aria-label=Save>X</button><button aria-disabled=true>D</button><p aria-hidden=true>hidden</p><span id=l>Label</span><button aria-labelledby=l>Y</button>",
    );
    let body = document.body().expect("body");
    let buttons: Vec<_> = document
        .descendants(body)
        .filter(|node| role(&document, *node).as_deref() == Some("button"))
        .collect();
    assert_eq!(name(&document, buttons[0]), "Save");
    assert!(is_disabled(&document, buttons[1]));
    assert_eq!(name(&document, buttons[2]), "Label");
    let hidden = document
        .descendants(body)
        .find(|node| {
            role(&document, *node).is_none()
                && document
                    .try_node(*node)
                    .and_then(|n| n.as_element())
                    .is_some_and(|e| e.local_name == "p")
        })
        .expect("p");
    assert!(is_hidden(&document, hidden));
}

#[test]
fn focus_order_skips_hidden_and_disabled_controls() {
    let document = doc(
        "<button>One</button><button disabled>Two</button><button aria-hidden=true>Three</button><a href=/x>Four</a><button aria-disabled=true>Five</button>",
    );
    let body = document.body().expect("body");
    let order = focus_order(&document, body);
    let names: Vec<String> = order.iter().map(|node| name(&document, *node)).collect();
    assert_eq!(names, vec!["One", "Four"]);
}

#[test]
fn access_snapshot_exposes_aria_attributes() {
    let document = doc(
        "<main><h1>T</h1><form><input aria-label=Email><button aria-disabled=true>Send</button></form></main>",
    );
    let body = document.body().expect("body");
    let nodes = collect(&document, body);
    assert!(nodes.iter().any(|node| node.role == "main"));
    assert!(
        nodes
            .iter()
            .any(|node| node.role == "heading" && node.name == "T")
    );
    assert!(
        nodes
            .iter()
            .any(|node| node.role == "textbox" && node.name == "Email")
    );
    assert!(
        nodes
            .iter()
            .any(|node| node.role == "button" && node.disabled)
    );
}

#[test]
fn input_types_get_specific_roles() {
    let document =
        doc("<input type=checkbox><input type=radio><input type=submit><input type=search><input>");
    let body = document.body().expect("body");
    let roles: Vec<String> = document
        .descendants(body)
        .filter_map(|node| role(&document, node))
        .collect();
    assert_eq!(
        roles,
        vec!["checkbox", "radio", "button", "searchbox", "textbox"]
    );
}

#[test]
fn hidden_aria_subtree_is_excluded() {
    let document = doc("<div aria-hidden=true><button>Hidden</button></div><button>Shown</button>");
    let body = document.body().expect("body");
    let nodes = collect(&document, body);
    assert!(nodes.iter().any(|node| node.name == "Shown"));
    assert!(!nodes.iter().any(|node| node.name == "Hidden"));
}

#[test]
fn html_boolean_hidden_and_inert_ignore_false_value() {
    // #2386: WHATWG HTML §6.1 — a boolean attribute is true by presence. Only
    // `aria-hidden` is an ARIA enumerated attribute whose "false" means visible.
    let document = doc("<button hidden=\"false\">Hidden</button>\
         <button inert=\"false\">Inert</button>\
         <button hidden>HiddenBare</button>\
         <button aria-hidden=\"false\">Shown</button>");
    let body = document.body().expect("body");
    let nodes = collect(&document, body);
    let names: Vec<_> = nodes.iter().map(|node| node.name.clone()).collect();
    assert!(
        !names.iter().any(|n| n == "Hidden"),
        "hidden=false still hides: {names:?}"
    );
    assert!(
        !names.iter().any(|n| n == "Inert"),
        "inert=false still hides: {names:?}"
    );
    assert!(
        !names.iter().any(|n| n == "HiddenBare"),
        "bare hidden hides: {names:?}"
    );
    assert!(
        names.iter().any(|n| n == "Shown"),
        "aria-hidden=false stays visible: {names:?}"
    );

    let focus: Vec<_> = focus_order(&document, body)
        .iter()
        .map(|node| name(&document, *node))
        .collect();
    assert!(
        !focus.iter().any(|n| n == "Hidden"),
        "hidden buttons must not be focusable"
    );
    assert!(
        !focus.iter().any(|n| n == "Inert"),
        "inert buttons must not be focusable"
    );
    assert!(focus.iter().any(|n| n == "Shown"));
}

#[test]
fn closed_dialog_is_hidden_and_modal_dialog_traps_focus() {
    let document = doc("<button>Outside</button>\
         <dialog><button>Closed</button></dialog>\
         <dialog open data-megi-modal=1><button>First</button><a href=/next>Next</a></dialog>");
    let body = document.body().expect("body");
    let order = focus_order(&document, body);
    let names: Vec<String> = order.iter().map(|node| name(&document, *node)).collect();
    assert_eq!(names, vec!["First", "Next"]);

    let nodes = collect(&document, body);
    assert_eq!(nodes[0].role, "dialog");
    assert!(nodes.iter().any(|n| n.name == "First"));
    assert!(!nodes.iter().any(|n| n.name == "Outside"));
    assert!(!nodes.iter().any(|n| n.name == "Closed"));
}

#[test]
fn snapshot_exposes_identity_parent_and_focusability() {
    let document = doc(
        "<main><h1>Title</h1><button id=b>Send</button><span aria-hidden=true>secret</span></main>",
    );
    let body = document.body().expect("body");
    let nodes = snapshot(&document, body);
    let button = nodes
        .iter()
        .find(|node| node.name == "Send")
        .expect("button node");
    assert_eq!(button.role, "button");
    assert!(button.focusable, "button must be keyboard reachable");
    assert!(
        button.parent.is_some(),
        "button must have an exposed parent"
    );
    assert!(
        !nodes.iter().any(|node| node.name == "secret"),
        "aria-hidden subtree must be excluded"
    );
}

#[test]
fn serialize_produces_consumable_json() {
    let document = doc("<button aria-label='Say \"hi\"'>Go</button>");
    let body = document.body().expect("body");
    let json = serialize(&document, body);
    assert!(json.starts_with('[') && json.ends_with(']'));
    assert!(json.contains("\"role\":\"button\""));
    assert!(json.contains("\"focusable\":true"));
    assert!(json.contains("\\\""), "quotes must be escaped");
}

#[test]
fn serialize_escapes_all_c0_controls_in_json() {
    // RFC 8259 §7: U+0000..U+001F must be escaped; emitted raw they make invalid JSON.
    let document = doc("<button aria-label='A&#x1;B&#x1b;C'>Go</button>");
    let body = document.body().expect("body");
    let json = serialize(&document, body);
    assert!(json.contains("\"name\":\"A\\u0001B\\u001bC\""), "{json:?}");
    assert!(
        !json.contains('\u{0001}'),
        "raw U+0001 is invalid JSON: {json:?}"
    );
    assert!(
        !json.contains('\u{001b}'),
        "raw U+001B is invalid JSON: {json:?}"
    );
    // This parser rejects unescaped controls, exactly like JavaScript's JSON.parse.
    crate::session::JsonParser::new(&json)
        .parse()
        .expect("accessibility serialization must be valid JSON");
}

#[test]
fn escape_json_handles_every_c0_control() {
    // RFC 8259 §7: the whole U+0000..U+001F range, not just \n, \r and \t.
    let escaped = escape_json(&(0u8..=0x1f).map(char::from).collect::<String>());
    for code in 0u8..=0x1f {
        match code {
            b'\n' => assert!(escaped.contains("\\n")),
            b'\r' => assert!(escaped.contains("\\r")),
            b'\t' => assert!(escaped.contains("\\t")),
            _ => assert!(
                escaped.contains(&format!("\\u{code:04x}")),
                "U+{code:04X} must be escaped"
            ),
        }
    }
    assert!(escaped.chars().all(|c| u32::from(c) >= 0x20));
}

#[test]
fn stacked_modal_dialogs_focus_topmost_modal() {
    let document = doc(
        "<dialog open data-megi-modal=1><button>Lower</button></dialog>\
         <dialog open data-megi-modal=2><button>Upper</button></dialog>",
    );
    let body = document.body().expect("body");
    let order = focus_order(&document, body);
    let names: Vec<String> = order.iter().map(|node| name(&document, *node)).collect();
    assert_eq!(names, vec!["Upper"]);
}

#[test]
fn snapshot_exposes_widget_states() {
    let document = doc("<input type=checkbox checked id=cb> \
         <button aria-pressed=true id=toggle>x</button> \
         <div role=button aria-expanded=false id=tree>x</div> \
         <h2 id=title>Title</h2> \
         <input type=text value=hello id=field>");
    let snap = crate::a11y::snapshot(&document, document.root());
    let find = |id: &str| {
        let node = document.get_element_by_id(id).expect("element");
        snap.iter()
            .find(|entry| entry.id == node)
            .expect("snapshot node")
    };
    assert_eq!(find("cb").checked, Some(true), "checked checkbox state");
    assert_eq!(find("toggle").pressed, Some(true), "aria-pressed state");
    assert_eq!(find("tree").expanded, Some(false), "aria-expanded state");
    assert_eq!(find("title").level, Some(2), "heading level");
    assert_eq!(find("field").value.as_deref(), Some("hello"), "input value");
}

#[cfg(feature = "a11y")]
#[test]
fn widget_states_map_to_accesskit_nodes() {
    use crate::a11y::SnapshotNode;
    use accesskit::{Action, Role, Toggled};
    let node = SnapshotNode {
        id: megi_webview::core::NodeId::from_index(1),
        parent: None,
        role: "checkbox".to_owned(),
        name: "Remember".to_owned(),
        disabled: false,
        hidden: false,
        focusable: true,
        checked: Some(true),
        pressed: None,
        expanded: None,
        level: None,
        value: None,
        live: None,
        description: String::new(),
    };
    let update = crate::a11y_backend::build_tree_update(std::slice::from_ref(&node), node.id);
    let (_, ak) = update.nodes.first().expect("one node");
    assert_eq!(ak.role(), Role::CheckBox);
    assert_eq!(
        ak.toggled(),
        Some(Toggled::True),
        "checked state must reach AT"
    );
    assert!(ak.supports_action(Action::Click));
}
