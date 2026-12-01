//! `document.write` / `document.writeln` (WHATWG HTML §6.2.3), split out of `parse.rs` so
//! each module keeps one responsibility and stays inside the size budget of AGENTS.md §4.
//!
//! Both entry points are variadic — «let *s* be the concatenation of all the arguments» — and
//! share one body, so the per-call and cumulative write budgets cannot diverge between them.

use super::*;

/// WHATWG HTML §6.2.3 (`document.write(...text)`): "Let *s* be the concatenation of all the
/// arguments." Both `write` and `writeln` are variadic, so every argument contributes;
/// reading `args[0]` alone silently drops the rest of the call.
fn document_write_arguments(args: &[JsValue], context: &mut Context) -> JsResult<String> {
    let mut text = String::new();
    for index in 0..args.len() {
        text.push_str(&arg_string(args, index, context)?);
    }
    Ok(text)
}

/// `document.writeln` is `write` plus a trailing newline (HTML §6.2.3, #1620).
pub(crate) fn document_writeln(
    _this: &JsValue,
    args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    let mut text = document_write_arguments(args, context)?;
    text.push('\n');
    write_text_into_document(text, context)
}

pub(crate) fn document_write(
    _this: &JsValue,
    args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    write_text_into_document(document_write_arguments(args, context)?, context)
}

/// Shared body of `write`/`writeln`: the HTML fragment parser appends `text` to the document
/// (HTML §6.2.3), charged against the per-call and per-document write budgets.
fn write_text_into_document(text: String, context: &mut Context) -> JsResult<JsValue> {
    const MAX_DOCUMENT_WRITE_INPUT: usize = 16 * 1024 * 1024;
    if text.len() > MAX_DOCUMENT_WRITE_INPUT {
        return Err(js_error(format!(
            "document.write input exceeds the per-call limit of {} bytes",
            MAX_DOCUMENT_WRITE_INPUT
        )));
    }
    with_context_host(context, |host| {
        if !charge_document_parse(host, text.len(), "document.write") {
            return;
        }
        let options = megi_html::ParseOptions {
            max_nodes: host.max_document_write_nodes,
            ..megi_html::ParseOptions::default()
        };
        let violations =
            megi_html::document_write_with_options(&mut host.document, &text, false, &options);
        // Surface parser truncation to script instead of silently discarding it (#431).
        if !violations.is_empty() {
            host.push_console(ConsoleEntry {
                level: "warn".to_string(),
                message: format!(
                    "document.write: {} parse limit violation(s) ({} node(s), {} depth, {} text bytes)",
                    violations.total(),
                    violations.nodes_exceeded,
                    violations.depth_exceeded,
                    violations.text_bytes_dropped,
                ),
            });
        }
        let target = host
            .document
            .body()
            .or_else(|| host.document.document_element())
            .unwrap_or_else(|| host.document.root());
        host.record_mutation(MutationRecord {
            kind: MutationKind::ChildList,
            target,
            name: None,
            old_value: None,
            added: Vec::new(),
            removed: Vec::new(),
        });
    });
    Ok(JsValue::undefined())
}
