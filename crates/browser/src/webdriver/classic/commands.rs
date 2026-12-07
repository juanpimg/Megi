//! Classic WebDriver command handlers, routed from [`super::dispatch`].

use serde_json::{Value, json};

use super::super::browsing_context::{is_allowed_url, navigate_context};
use super::super::{BiDiContext, BiDiSession};
use super::{error, invalid_argument, success, unknown_command, unknown_method};

pub(super) fn route_session(
    session: &mut BiDiSession,
    method: &str,
    rest: &[&str],
    body: &[u8],
) -> (u16, Value) {
    match rest {
        [] => match method {
            "DELETE" => delete_session(session),
            _ => unknown_method(),
        },
        ["url"] => match method {
            "POST" => navigate(session, body),
            "GET" => get_url(session),
            _ => unknown_method(),
        },
        ["title"] => match method {
            "GET" => get_title(session),
            _ => unknown_method(),
        },
        ["execute", "sync"] => match method {
            "POST" => execute_sync(session, body),
            _ => unknown_method(),
        },
        ["window"] => match method {
            "GET" => get_window(session),
            "POST" => switch_window(session, body),
            _ => unknown_method(),
        },
        ["window", "handles"] => match method {
            "GET" => get_window_handles(session),
            _ => unknown_method(),
        },
        ["window", "rect"] => match method {
            "GET" => get_window_rect(session),
            "POST" => set_window_rect(session, body),
            _ => unknown_method(),
        },
        ["timeouts"] => match method {
            "GET" => get_timeouts(session),
            "POST" => set_timeouts(session, body),
            _ => unknown_method(),
        },
        ["screenshot"] => match method {
            "GET" => screenshot(session),
            _ => unknown_method(),
        },
        _ => unknown_command(method, rest),
    }
}

// --- Session commands (W3C WebDriver §8.2) ---------------------------------

pub(super) fn new_session(session: &mut BiDiSession, body: &[u8]) -> (u16, Value) {
    if session.classic.session_id.is_some() {
        return error(
            500,
            "session not created",
            "a Megi classic WebDriver session is already active",
        );
    }
    let request = match parse_body(body) {
        Ok(request) => request,
        Err(response) => return response,
    };
    let capabilities = request
        .get("capabilities")
        .cloned()
        .unwrap_or_else(|| json!({}));
    let always = capabilities
        .get("alwaysMatch")
        .cloned()
        .unwrap_or_else(|| json!({}));
    let first = capabilities
        .get("firstMatch")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_else(|| vec![json!({})]);
    let matched = first.iter().any(|candidate| {
        let merged = merge_capabilities(&always, candidate);
        merged
            .get("browserName")
            .and_then(Value::as_str)
            .is_none_or(|name| name == "megi")
    });
    if !matched {
        return error(
            500,
            "session not created",
            "no matching capabilities (browserName must be \"megi\")",
        );
    }
    let id = session.classic.allocate_id();
    let context = session.allocate_context().id.clone();
    session.classic.context_id = Some(context);
    session.classic.session_id = Some(id.clone());
    let timeouts = session.classic.timeouts_json();
    success(json!({
        "sessionId": id,
        "capabilities": {
            "browserName": "megi",
            "browserVersion": env!("CARGO_PKG_VERSION"),
            "platformName": std::env::consts::OS,
            "setWindowRect": true,
            "timeouts": timeouts,
        }
    }))
}

fn merge_capabilities(always: &Value, candidate: &Value) -> Value {
    let mut merged = always.as_object().cloned().unwrap_or_default();
    if let Some(candidate) = candidate.as_object() {
        for (key, value) in candidate {
            merged.insert(key.clone(), value.clone());
        }
    }
    Value::Object(merged)
}

fn delete_session(session: &mut BiDiSession) -> (u16, Value) {
    if let Some(context) = session.classic.context_id.take() {
        let _ = session.close_context(&context);
    }
    session.classic.session_id = None;
    success(Value::Null)
}

// --- Navigation and script commands (§8.4, §8.6, §19.2) --------------------

fn navigate(session: &mut BiDiSession, body: &[u8]) -> (u16, Value) {
    let request = match parse_body(body) {
        Ok(request) => request,
        Err(response) => return response,
    };
    let Some(url) = request.get("url").and_then(Value::as_str) else {
        return invalid_argument("missing url");
    };
    if !is_allowed_url(url) {
        return invalid_argument(&format!("unsupported URL scheme: {url}"));
    }
    let options = session.options.clone();
    let nav_id = session.allocate_nav_id();
    let context = match context(session) {
        Ok(context) => context,
        Err(response) => return response,
    };
    match navigate_context(context, url, &options, &nav_id) {
        Ok(_) => success(Value::Null),
        Err((code, message)) => map_bidi_error(code, &message),
    }
}

fn get_url(session: &mut BiDiSession) -> (u16, Value) {
    match context(session) {
        Ok(context) => success(Value::String(context.url.clone())),
        Err(response) => response,
    }
}

fn get_title(session: &mut BiDiSession) -> (u16, Value) {
    let context = match context(session) {
        Ok(context) => context,
        Err(response) => return response,
    };
    let title = context
        .render
        .as_ref()
        .and_then(|output| crate::title::document_title(&output.document))
        .unwrap_or_default();
    success(Value::String(title))
}

fn execute_sync(session: &mut BiDiSession, body: &[u8]) -> (u16, Value) {
    let request = match parse_body(body) {
        Ok(request) => request,
        Err(response) => return response,
    };
    let Some(script) = request.get("script").and_then(Value::as_str) else {
        return invalid_argument("missing script");
    };
    let arguments = request
        .get("args")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let arguments = arguments
        .iter()
        .map(ToString::to_string)
        .collect::<Vec<_>>()
        .join(", ");
    // W3C WebDriver §19.2 Execute Script: the body is wrapped in a function whose
    // parameters are the command arguments; the return value is JSON-serialized.
    // The engine's realm is rebuilt per call, so `arguments` is materialized from
    // the JSON arguments instead of relying on a persistent call frame.
    let wrapped =
        format!("JSON.stringify((function () {{\nvar arguments = [{arguments}];\n{script}\n}})())");
    let context = match context(session) {
        Ok(context) => context,
        Err(response) => return response,
    };
    let outcome = match context.render.as_mut() {
        Some(output) => megi_webview::render::evaluate_on_document(
            &mut output.document,
            &output.styles,
            &wrapped,
            &context.url,
        ),
        None => megi_webview::render::evaluate_expression(&wrapped),
    };
    match outcome {
        Ok(raw) => success(deserialize_script_result(&raw)),
        Err(message) => error(500, "javascript error", &message),
    }
}

fn deserialize_script_result(raw: &str) -> Value {
    match raw {
        "undefined" => Value::Null,
        _ => serde_json::from_str(raw).unwrap_or_else(|_| Value::String(raw.to_owned())),
    }
}

// --- Window commands (§8.3) -------------------------------------------------

fn get_window(session: &mut BiDiSession) -> (u16, Value) {
    match session.classic.context_id.clone() {
        Some(id) => success(Value::String(id)),
        None => no_such_window(),
    }
}

fn get_window_handles(session: &mut BiDiSession) -> (u16, Value) {
    match session.classic.context_id.clone() {
        Some(id) => success(json!([id])),
        None => no_such_window(),
    }
}

fn switch_window(session: &mut BiDiSession, body: &[u8]) -> (u16, Value) {
    let request = match parse_body(body) {
        Ok(request) => request,
        Err(response) => return response,
    };
    let Some(handle) = request.get("handle").and_then(Value::as_str) else {
        return invalid_argument("missing handle");
    };
    if session.classic.context_id.as_deref() == Some(handle) {
        success(Value::Null)
    } else {
        no_such_window()
    }
}

fn window_rect_json(session: &BiDiSession) -> Value {
    let viewport = &session.options.viewport;
    json!({
        "x": 0,
        "y": 0,
        "width": viewport.width,
        "height": viewport.height,
    })
}

fn get_window_rect(session: &mut BiDiSession) -> (u16, Value) {
    success(window_rect_json(session))
}

fn set_window_rect(session: &mut BiDiSession, body: &[u8]) -> (u16, Value) {
    let request = match parse_body(body) {
        Ok(request) => request,
        Err(response) => return response,
    };
    let mut width = session.options.viewport.width;
    let mut height = session.options.viewport.height;
    for (key, slot) in [("width", &mut width), ("height", &mut height)] {
        match request.get(key) {
            None | Some(Value::Null) => {}
            Some(value) => match value.as_u64().and_then(|v| u32::try_from(v).ok()) {
                Some(value) => *slot = value,
                None => return invalid_argument(&format!("invalid {key}")),
            },
        }
    }
    match megi_webview::render::Viewport::new(width, height) {
        Ok(viewport) => session.options.viewport = viewport,
        Err(_) => return invalid_argument("invalid window dimensions"),
    }
    success(window_rect_json(session))
}

// --- Timeouts and screenshot (§8.6, §8.8) -----------------------------------

fn get_timeouts(session: &mut BiDiSession) -> (u16, Value) {
    success(session.classic.timeouts_json())
}

fn set_timeouts(session: &mut BiDiSession, body: &[u8]) -> (u16, Value) {
    let request = match parse_body(body) {
        Ok(request) => request,
        Err(response) => return response,
    };
    let mut next = session.classic.timeouts.clone();
    for (key, slot) in [
        ("script", &mut next.script),
        ("pageLoad", &mut next.page_load),
        ("implicit", &mut next.implicit),
    ] {
        match request.get(key) {
            None => {}
            Some(value) => match value.as_u64() {
                Some(value) => *slot = value,
                None => return invalid_argument(&format!("invalid {key} timeout")),
            },
        }
    }
    session.classic.timeouts = next;
    success(Value::Null)
}

fn screenshot(session: &mut BiDiSession) -> (u16, Value) {
    let context = match context(session) {
        Ok(context) => context,
        Err(response) => return response,
    };
    let Some(output) = context.render.as_mut() else {
        return error(500, "unable to capture screen", "no document rendered");
    };
    success(Value::String(megi_webview::net::base64_encode(
        output.png_bytes(),
    )))
}

// --- Shared helpers --------------------------------------------------------

fn context(session: &mut BiDiSession) -> Result<&mut BiDiContext, (u16, Value)> {
    let id = session
        .classic
        .context_id
        .clone()
        .ok_or_else(no_such_window)?;
    session
        .find_context_mut(&id)
        .ok_or_else(|| no_such_window_value(&id))
}

fn parse_body(body: &[u8]) -> Result<Value, (u16, Value)> {
    if body.is_empty() {
        return Ok(json!({}));
    }
    serde_json::from_slice(body)
        .map_err(|error| invalid_argument(&format!("invalid JSON: {error}")))
}

fn no_such_window() -> (u16, Value) {
    error(404, "no such window", "no window is open")
}

fn no_such_window_value(id: &str) -> (u16, Value) {
    error(404, "no such window", &format!("unknown window {id}"))
}

fn map_bidi_error(code: &str, message: &str) -> (u16, Value) {
    match code {
        "invalid argument" => invalid_argument(message),
        "no such frame" => error(404, "no such window", message),
        _ => error(500, "unknown error", message),
    }
}
