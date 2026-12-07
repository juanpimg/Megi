//! Classic WebDriver element commands (W3C WebDriver §12) over the live DOM.
//!
//! Element references are the spec-literal `element-6066-11e4-a52e-4f735466cecf`
//! object (§12); the opaque id maps to an arena [`NodeId`] inside one browsing
//! context and is cleared on navigation, so old handles answer
//! `stale element reference`. Clicking first dispatches a synthetic `click` through
//! the persistent realm's `EventTarget` (WHATWG DOM §2.9), then runs the shell's
//! hit-testing (form controls and links) unless a listener called `preventDefault()`.

use megi_webview::core::{Document, NodeId};
use serde_json::{Value, json};

use super::super::BiDiSession;
use super::super::input::click_at;
use super::{
    error, invalid_argument, no_such_window, no_such_window_value, parse_body, success,
    unknown_command,
};

/// Border-box rectangle `(x, y, width, height)` in CSS pixels.
type BoxRect = (f32, f32, f32, f32);

/// Command outcome: HTTP status plus the JSON payload.
type CommandReply = (u16, Value);

/// [`node_rect`] outcome: a rectangle, an unrendered element, or a command error.
type RectReply = Result<Option<BoxRect>, CommandReply>;

/// W3C WebDriver §12 element reference object.
fn element_reference(id: &str) -> Value {
    json!({ "element-6066-11e4-a52e-4f735466cecf": id })
}

pub(super) fn find_element(session: &mut BiDiSession, body: &[u8], all: bool) -> (u16, Value) {
    let request = match parse_body(body) {
        Ok(request) => request,
        Err(response) => return response,
    };
    let using = request.get("using").and_then(Value::as_str).unwrap_or("");
    let selector = request.get("value").and_then(Value::as_str).unwrap_or("");
    if using != "css selector" {
        return invalid_argument("only the css selector location strategy is supported");
    }
    let index = match context_index(session) {
        Ok(index) => index,
        Err(response) => return response,
    };
    let nodes: Vec<NodeId> = {
        let context = &session.contexts[index];
        match context.render.as_ref() {
            Some(output) if all => {
                megi_webview::css::query::query_selector_all(&output.document, selector)
            }
            Some(output) => megi_webview::css::query::query_selector(&output.document, selector)
                .into_iter()
                .collect(),
            None => Vec::new(),
        }
    };
    if nodes.is_empty() && !all {
        return error(
            404,
            "no such element",
            &format!("no element matches {selector}"),
        );
    }
    let references: Vec<Value> = nodes
        .into_iter()
        .map(|node| {
            let id = session.classic.allocate_element_id();
            session.contexts[index].elements.insert(id.clone(), node);
            element_reference(&id)
        })
        .collect();
    if all {
        success(Value::Array(references))
    } else {
        success(references.into_iter().next().unwrap_or(Value::Null))
    }
}

pub(super) fn route_element(
    session: &mut BiDiSession,
    method: &str,
    element_id: &str,
    rest: &[&str],
    _body: &[u8],
) -> (u16, Value) {
    match (method, rest) {
        ("GET", ["text"]) => read(session, element_id, |document, node| {
            Value::String(document.text_content(node).trim().to_owned())
        }),
        ("GET", ["name"]) => read(session, element_id, |document, node| {
            let name = document
                .node(node)
                .as_element()
                .map(|element| element.tag_name())
                .unwrap_or_default();
            Value::String(name)
        }),
        ("GET", ["attribute", name]) => read(session, element_id, |document, node| {
            document
                .node(node)
                .as_element()
                .and_then(|element| element.get_attribute(name))
                .map(|value| Value::String(value.to_owned()))
                .unwrap_or(Value::Null)
        }),
        ("GET", ["property", name]) => read(session, element_id, |document, node| {
            property(document, node, name)
        }),
        ("GET", ["rect"]) => match node_rect(session, element_id) {
            Ok(Some((x, y, width, height))) => success(json!({
                "x": x, "y": y, "width": width, "height": height,
            })),
            // An element without a laid-out box reports an empty rectangle (§12.4.7).
            Ok(None) => success(json!({ "x": 0, "y": 0, "width": 0, "height": 0 })),
            Err(response) => response,
        },
        ("GET", ["displayed"]) => match locate(session, element_id) {
            Some((index, node)) => {
                let displayed = session.contexts[index]
                    .render
                    .as_ref()
                    .and_then(|output| layout_rect(&output.layout, node))
                    .is_some();
                success(Value::Bool(displayed))
            }
            None => stale(element_id),
        },
        ("GET", ["enabled"]) => read(session, element_id, |document, node| {
            let disabled = document
                .node(node)
                .as_element()
                .is_some_and(|element| element.has_attribute("disabled"));
            Value::Bool(!disabled)
        }),
        ("GET", ["selected"]) => read(session, element_id, |document, node| {
            let selected = document.node(node).as_element().is_some_and(|element| {
                element.has_attribute("selected") || element.has_attribute("checked")
            });
            Value::Bool(selected)
        }),
        ("POST", ["click"]) => click(session, element_id),
        _ => unknown_command(method, rest),
    }
}

fn read(
    session: &mut BiDiSession,
    element_id: &str,
    read: impl FnOnce(&Document, NodeId) -> Value,
) -> (u16, Value) {
    let Some((index, node)) = locate(session, element_id) else {
        return stale(element_id);
    };
    let Some(output) = session.contexts[index].render.as_ref() else {
        return error(500, "unknown error", "no document is loaded in this window");
    };
    success(read(&output.document, node))
}

fn property(document: &Document, node: NodeId, name: &str) -> Value {
    let Some(element) = document.node(node).as_element() else {
        return Value::Null;
    };
    match name {
        "value" => element
            .get_attribute("value")
            .map(|value| Value::String(value.to_owned()))
            .unwrap_or_else(|| Value::String(document.text_content(node))),
        "checked" => Value::Bool(element.has_attribute("checked")),
        "selected" => Value::Bool(element.has_attribute("selected")),
        "disabled" => Value::Bool(element.has_attribute("disabled")),
        "textContent" => Value::String(document.text_content(node)),
        _ => element
            .get_attribute(name)
            .map(|value| Value::String(value.to_owned()))
            .unwrap_or(Value::Null),
    }
}

fn click(session: &mut BiDiSession, element_id: &str) -> (u16, Value) {
    let Some((index, node)) = locate(session, element_id) else {
        return stale(element_id);
    };
    let Some((x, y, width, height)) = session.contexts[index]
        .render
        .as_ref()
        .and_then(|output| layout_rect(&output.layout, node))
    else {
        return error(400, "element not interactable", "element has no layout box");
    };
    // W3C WebDriver §12.4.4: fire a synthetic click before the default action. The
    // realm's EventTarget runs inline/registered listeners; a cancelled event skips
    // the shell's form/link handling. The shell click path itself is unchanged.
    match session.contexts[index].dispatch_click(node) {
        Ok(false) => return success(Value::Null),
        Ok(true) => {}
        Err(message) => return error(500, "javascript error", &message),
    }
    let options = session.options.clone();
    let nav_id = session.allocate_nav_id();
    let context = &mut session.contexts[index];
    click_at(
        context,
        x + width / 2.0,
        y + height / 2.0,
        &options,
        &nav_id,
    );
    success(Value::Null)
}

fn node_rect(session: &BiDiSession, element_id: &str) -> RectReply {
    let Some((index, node)) = locate(session, element_id) else {
        return Err(stale(element_id));
    };
    let Some(output) = session.contexts[index].render.as_ref() else {
        return Err(error(
            500,
            "unknown error",
            "no document is loaded in this window",
        ));
    };
    Ok(layout_rect(&output.layout, node))
}

/// Border-box rectangle of the first laid-out box generated by `target`.
fn layout_rect(layout: &megi_webview::layout::LayoutBox, target: NodeId) -> Option<BoxRect> {
    let mut stack = vec![layout];
    while let Some(item) = stack.pop() {
        if item.node_id() == Some(target) {
            let rect = item.dimensions.border_box();
            if rect.width > 0.0 && rect.height > 0.0 {
                return Some((rect.x, rect.y, rect.width, rect.height));
            }
        }
        stack.extend(item.children.iter());
    }
    None
}

fn stale(element_id: &str) -> (u16, Value) {
    error(
        404,
        "stale element reference",
        &format!("unknown element reference {element_id}"),
    )
}

/// Index of the current classic browsing context, or the spec `no such window` error.
fn context_index(session: &BiDiSession) -> Result<usize, (u16, Value)> {
    let id = session
        .classic
        .context_id
        .as_deref()
        .ok_or_else(no_such_window)?;
    session
        .contexts
        .iter()
        .position(|context| context.id == id)
        .ok_or_else(|| no_such_window_value(id))
}

/// Finds the browsing context holding `element_id` and the arena node it names.
fn locate(session: &BiDiSession, element_id: &str) -> Option<(usize, NodeId)> {
    session
        .contexts
        .iter()
        .enumerate()
        .find_map(|(index, context)| {
            context
                .elements
                .get(element_id)
                .copied()
                .map(|node| (index, node))
        })
}
