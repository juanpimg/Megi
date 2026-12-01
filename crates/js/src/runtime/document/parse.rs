use super::*;

// ---------------------------------------------------------------------------
// document methods/accessors
// ---------------------------------------------------------------------------

/// `document.readyState` — `loading` during evaluation; the host updates it with
/// [`JsRuntime::set_ready_state`].
pub(crate) fn document_ready_state(
    _this: &JsValue,
    _args: &[JsValue],
    _context: &mut Context,
) -> JsResult<JsValue> {
    let state = with_context_host(_context, |host| host.ready_state.clone())
        .unwrap_or_else(|| "loading".to_string());
    Ok(JsValue::from(js_string!(state)))
}

/// `document.defaultView` (HTML §7.3.3): the `WindowProxy` of the browsing context that
/// owns this document, i.e. the realm's global object, or `null` without one.
///
/// jQuery's `.fn.offset()` getter reads `el.ownerDocument.defaultView.pageYOffset` right
/// after `getBoundingClientRect()`, so a missing `defaultView` throws on the very next
/// property access and aborts the same DataTables probe that `getClientRects()` unblocks.
pub(crate) fn document_default_view(
    _this: &JsValue,
    _args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    Ok(JsValue::from(context.global_object()))
}

/// `document.close()` — no-op kept for script compatibility (parsing is host-driven).
pub(crate) fn document_close(
    _this: &JsValue,
    _args: &[JsValue],
    _context: &mut Context,
) -> JsResult<JsValue> {
    Ok(JsValue::undefined())
}

/// Charges `bytes` of markup parsing against the document's cumulative budget.
///
/// `document.write`, `innerHTML`, `outerHTML` and `insertAdjacentHTML` all parse
/// attacker-controlled markup; each parse is bounded per call, but a script loop could
/// otherwise force thousands of large parses. The byte budget is shared with the node cap
/// enforced by the parser ([`Host::max_document_write_nodes`]). Returns `false` when the
/// assignment must be ignored.
pub(crate) fn charge_document_parse(host: &mut Host, bytes: usize, sink: &str) -> bool {
    let total = host.document_write_bytes.saturating_add(bytes);
    if total > host.max_document_write_bytes || host.document.len() >= host.max_document_write_nodes
    {
        if !host.document_write_warned {
            host.document_write_warned = true;
            host.push_console(ConsoleEntry {
                level: "warn".to_string(),
                message: format!(
                    "{sink} ignored: the cumulative document budget ({} bytes / {} nodes) is exhausted",
                    host.max_document_write_bytes, host.max_document_write_nodes
                ),
            });
        }
        host.document_write_bytes = total;
        return false;
    }
    host.document_write_bytes = total;
    true
}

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

pub(crate) fn document_get_element_by_id(
    _this: &JsValue,
    args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    let id = arg_string(args, 0, context)?;
    let node = with_context_host(context, |host| host.document.get_element_by_id(&id)).flatten();
    wrap_optional(context, node)
}

pub(crate) fn document_get_elements_by_tag_name(
    _this: &JsValue,
    args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    let name = arg_string(args, 0, context)?;
    let nodes = with_context_host(context, |host| {
        host.document.get_elements_by_tag_name(&name)
    })
    .unwrap_or_default();
    node_list(context, nodes)
}

pub(crate) fn document_get_elements_by_class_name(
    _this: &JsValue,
    args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    let class = arg_string(args, 0, context)?;
    let nodes = with_context_host(context, |host| {
        host.document.get_elements_by_class_name(&class)
    })
    .unwrap_or_default();
    node_list(context, nodes)
}

/// WHATWG HTML §3.1.7: `document.getElementsByName(elementName)` collects the HTML
/// elements whose `name` attribute is exactly `elementName`, in tree order. GitHub's
/// `core-*.js` falls back to it from the `#fragment` lookup that `getElementById` misses.
pub(crate) fn document_get_elements_by_name(
    _this: &JsValue,
    args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    let name = arg_string(args, 0, context)?;
    let nodes = with_context_host(context, |host| host.document.get_elements_by_name(&name))
        .unwrap_or_default();
    node_list(context, nodes)
}

pub(crate) fn document_query_selector(
    _this: &JsValue,
    args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    let selector = arg_string(args, 0, context)?;
    let node = with_context_host(context, |host| {
        megi_css::query::try_query_selector(&host.document, &selector)
    });
    match node {
        Some(Ok(node)) => wrap_optional(context, node),
        Some(Err(error)) => Err(crate::runtime::dom_utils::selector_syntax_error(&error)),
        None => wrap_optional(context, None),
    }
}

pub(crate) fn document_query_selector_all(
    _this: &JsValue,
    args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    let selector = arg_string(args, 0, context)?;
    let nodes = with_context_host(context, |host| {
        megi_css::query::try_query_selector_all(&host.document, &selector)
    });
    match nodes {
        Some(Ok(nodes)) => node_list(context, nodes),
        Some(Err(error)) => Err(crate::runtime::dom_utils::selector_syntax_error(&error)),
        None => node_list(context, Vec::new()),
    }
}

pub(crate) fn document_create_document_fragment(
    _this: &JsValue,
    _args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    let fragment = with_context_host(context, |host| host.document.create_document_fragment())
        .ok_or_else(|| js_error("no active JavaScript host"))?;
    wrap_node(context, fragment)
}

pub(crate) fn is_valid_element_name(name: &str) -> bool {
    let mut chars = name.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    let valid_start = first.is_ascii_alphabetic() || first == '_' || first == ':';
    if !valid_start {
        return false;
    }
    chars.all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '-' | '.' | '_' | ':'))
}

/// Collects connected elements to upgrade in shadow-including tree order.
/// WHATWG Custom Elements §4.2: upgrade reactions run for connected candidates only.
fn upgrade_candidates(host: &Host, name: &str) -> Vec<NodeId> {
    let mut candidates = Vec::new();
    let mut visited = std::collections::HashSet::new();
    let mut stack = vec![host.document.root()];
    while let Some(node_id) = stack.pop() {
        if !visited.insert(node_id) {
            continue;
        }
        if let Some(node) = host.document.try_node(node_id)
            && let megi_core::NodeKind::Element(data) = &node.kind
            && data.namespace == Namespace::Html
            && data.local_name == name
            && !host.custom_element_upgraded.contains_key(&node_id)
        {
            candidates.push(node_id);
        }
        // LIFO: push light children first so shadow trees are visited before them.
        for child in host
            .document
            .children(node_id)
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
        {
            stack.push(child);
        }
        if let Some(shadow) = host.shadow_roots.get(&node_id) {
            for child in host
                .document
                .children(*shadow)
                .collect::<Vec<_>>()
                .into_iter()
                .rev()
            {
                stack.push(child);
            }
        }
    }
    candidates
}

/// `customElements.define(name, constructor)` (#1541): registers a constructor for a custom tag.
/// The name must contain a hyphen (Custom Elements spec). The constructor is stored on the global
/// object under an opaque key so `createElement` can invoke it to upgrade new instances.
pub(crate) fn custom_elements_define(
    _this: &JsValue,
    args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    let name = arg_string(args, 0, context)?.to_ascii_lowercase();
    if !name.contains('-') || !is_valid_element_name(&name) {
        return Err(js_error(format!(
            "NotSupportedError: `{name}` is not a valid custom element name"
        )));
    }
    let constructor = args
        .get(1)
        .and_then(JsValue::as_callable)
        .ok_or_else(|| js_error("TypeError: custom element constructor must be callable"))?
        .clone();
    // WHATWG Custom Elements §4.2: customized built-ins keep the extended local name;
    // autonomous definitions create elements named after the definition itself.
    let extends_name = args
        .get(2)
        .and_then(JsValue::as_string)
        .map(|text| text.to_std_string_escaped().to_ascii_lowercase())
        .filter(|text| !text.is_empty());
    let local_name = extends_name.clone().unwrap_or_else(|| name.clone());
    let handle = with_context_host(context, |host| {
        if let Some(existing) = host.custom_elements.get(&name) {
            return *existing;
        }
        let handle = host.custom_element_next_handle;
        host.custom_element_next_handle = host.custom_element_next_handle.wrapping_add(1);
        host.custom_elements.insert(name.clone(), handle);
        // WHATWG HTML §4.13.5: the name now has a definition. The style engine never sees this
        // registry (the realm owns a clone of the document), so mirror the definition into the
        // document, which is what `:defined` (Selectors Level 4 §5.4) answers from.
        host.document.define_custom_element(&name);
        if let Some(extends) = extends_name.as_deref() {
            host.custom_element_extends
                .insert(name.clone(), extends.to_owned());
        }
        handle
    })
    .ok_or_else(|| js_error("no active JavaScript host"))?;
    context
        .global_object()
        .set(
            js_string!(format!("__megi_ce_{handle}")),
            JsValue::from(constructor.clone()),
            false,
            context,
        )
        .map_err(|error| js_error(error.to_string()))?;
    // WHATWG HTML §4.13.5: `observedAttributes` is got once per definition, by the
    // `CustomElementRegistry` wrapper that also runs the WebIDL sequence conversion. The
    // converted list arrives as the fourth argument so the getter is not observed twice.
    let mut observed = Vec::new();
    if let Some(list) = args.get(3).and_then(JsValue::as_object) {
        let length = list
            .get(js_string!("length"), context)
            .ok()
            .and_then(|value| value.as_number())
            .filter(|length| length.is_finite() && *length > 0.0)
            .map_or(0, |length| (length as usize).min(1024));
        for index in 0..length {
            if let Ok(item) = list.get(js_string!(format!("{index}")), context)
                && let Some(text) = item.as_string()
            {
                observed.push(text.to_std_string_escaped());
            }
        }
    }
    let _ = with_context_host(context, |host| {
        host.custom_element_observed.insert(name.clone(), observed);
    });
    let candidates = with_context_host(context, |host| upgrade_candidates(host, &local_name))
        .unwrap_or_default();
    for node in candidates {
        let skip = with_context_host(context, |host| {
            if host.custom_element_upgraded.contains_key(&node) {
                return true;
            }
            host.custom_element_upgraded.insert(node, name.clone());
            host.custom_element_upgrade_target = Some(node);
            false
        })
        .unwrap_or(true);
        if skip {
            continue;
        }
        // WHATWG Custom Elements §4.2: upgrade reactions reuse the connected element.
        let _ = constructor.construct(&[], Some(&constructor), context);
        let _ = with_context_host(context, |host| host.custom_element_upgrade_target.take());
        // WHATWG HTML §4.13.5 "upgrade an element" step 9: a successful upgrade of a
        // connected element enqueues `connectedCallback`.
        crate::runtime::custom_elements::enqueue_connected(context, node);
    }
    // Invoking the reactions here matches browsers: `customElements.define()` invokes the
    // queued upgrade reactions synchronously before it returns.
    crate::runtime::custom_elements::flush_custom_elements(context)?;
    Ok(JsValue::undefined())
}

/// `customElements.get(name)` — returns the registered constructor or `undefined`.
pub(crate) fn custom_elements_get(
    _this: &JsValue,
    args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    let name = arg_string(args, 0, context)?.to_ascii_lowercase();
    let handle =
        with_context_host(context, |host| host.custom_elements.get(&name).copied()).flatten();
    match handle {
        Some(handle) => context
            .global_object()
            .get(js_string!(format!("__megi_ce_{handle}")), context)
            .map_err(|error| js_error(error.to_string())),
        None => Ok(JsValue::undefined()),
    }
}
