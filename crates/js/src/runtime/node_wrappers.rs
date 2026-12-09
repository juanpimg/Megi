use super::*;

// ---------------------------------------------------------------------------
// Node wrappers
// ---------------------------------------------------------------------------

/// Creates the JS wrapper for a side-table node handle (shared with events/utilities).
pub(crate) fn wrap_handle_public(context: &mut Context, handle: u32) -> JsResult<JsValue> {
    node_wrapper(context, handle)
}

/// Creates a JS wrapper for `node_id`, reusing the realm's cached object (identity).
pub(crate) fn node_wrapper(context: &mut Context, handle: u32) -> JsResult<JsValue> {
    let cache = context
        .global_object()
        .get(js_string!("__megi_wrappers"), context)
        .ok()
        .and_then(|value| value.as_object());
    if let Some(cache) = &cache
        && let Ok(existing) = cache.get(js_string!(handle.to_string()), context)
        && existing.is_object()
    {
        return Ok(existing);
    }
    type Prepared<'a> = (
        &'a str,
        boa_engine::object::builtins::JsFunction,
        Option<boa_engine::object::builtins::JsFunction>,
    );
    let mut prepared: Vec<Prepared<'_>> = Vec::with_capacity(ACCESSORS.len());
    for (name, kind) in ACCESSORS {
        let (get, set): AccessorPair = accessor_functions(kind);
        prepared.push((
            name,
            accessor_fn(context, get),
            set.map(|set| accessor_fn(context, set)),
        ));
    }
    let inline_accessors: Vec<(
        &'static str,
        boa_engine::object::builtins::JsFunction,
        boa_engine::object::builtins::JsFunction,
    )> = crate::events::inline_node_accessors()
        .into_iter()
        .map(|(name, get, set)| (name, accessor_fn(context, get), accessor_fn(context, set)))
        .collect();
    let mut init = ObjectInitializer::new(context);
    // `__megi_node` is the Rust side-table handle; it must never be writable, enumerable or
    // configurable from script, otherwise a forged value repoints the wrapper (#644).
    init.property(
        js_string!("__megi_node"),
        f64::from(handle),
        Attribute::default(),
    );
    for (name, get, set) in prepared {
        init.accessor(js_string!(name), Some(get), set, Attribute::all());
    }
    for (name, get, set) in inline_accessors {
        init.accessor(js_string!(name), Some(get), Some(set), Attribute::all());
    }
    // Methods.
    for (name, length, function) in [
        (
            "setAttribute",
            2usize,
            node_set_attribute as fn(&JsValue, &[JsValue], &mut Context) -> JsResult<JsValue>,
        ),
        ("getAttribute", 1, node_get_attribute),
        ("getAttributeNode", 1, node_get_attribute_node),
        ("removeAttributeNode", 1, node_remove_attribute_node),
        ("removeAttribute", 1, node_remove_attribute),
        ("hasAttribute", 1, node_has_attribute),
        ("appendChild", 1, node_append_child),
        ("insertBefore", 2, node_insert_before),
        ("removeChild", 1, node_remove_child),
        ("replaceChild", 2, node_replace_child),
        ("replaceWith", 0, node_replace_with),
        ("contains", 1, node_contains),
        ("isSameNode", 1, node_is_same_node),
        ("matches", 1, node_matches),
        ("closest", 1, node_closest),
        ("getElementsByTagName", 1, node_get_elements_by_tag_name),
        ("getElementsByClassName", 1, node_get_elements_by_class_name),
        ("querySelector", 1, node_query_selector),
        ("querySelectorAll", 1, node_query_selector_all),
        ("insertAdjacentHTML", 2, node_insert_adjacent_html),
        ("insertAdjacentText", 2, node_insert_adjacent_text),
        ("insertAdjacentElement", 2, node_insert_adjacent_element),
        ("toggleAttribute", 1, node_toggle_attribute),
        ("getAttributeNames", 0, node_get_attribute_names),
        ("hasAttributes", 0, node_has_attributes),
        ("cloneNode", 1, node_clone_node),
        ("normalize", 0, node_normalize),
        ("compareDocumentPosition", 1, node_compare_document_position),
        ("focus", 0, node_focus),
        ("blur", 0, node_blur),
        ("scrollIntoView", 0, node_scroll_into_view),
        ("getBoundingClientRect", 0, node_get_bounding_client_rect),
        // CSSOM View §3.3: list form of the border-area geometry (jQuery's `.offset()`).
        ("getClientRects", 0, node_get_client_rects),
        ("checkValidity", 0, node_check_validity),
        ("reportValidity", 0, node_report_validity),
        ("setCustomValidity", 1, node_set_custom_validity),
        ("requestSubmit", 0, node_request_submit),
        ("submit", 0, node_submit),
        ("reset", 0, node_reset),
        ("attachShadow", 1, node_attach_shadow),
        ("getRootNode", 0, node_get_root_node),
        ("assignedNodes", 0, slot_assigned_nodes),
        ("assignedElements", 0, slot_assigned_elements),
        ("getContext", 1, canvas_get_context),
        ("show", 0, node_dialog_show),
        ("showModal", 0, node_dialog_show_modal),
        ("close", 1, node_dialog_close),
        ("insertRow", 1, node_table_insert_row),
        ("deleteRow", 1, node_table_delete_row),
        ("createTBody", 0, node_table_create_t_body),
        (
            "createTreeWalker",
            1,
            crate::runtime::document::document_create_tree_walker,
        ),
        ("insertCell", 1, node_row_insert_cell),
    ] {
        init.function(native(function), js_string!(name), length);
    }
    for (name, length, function) in crate::events::node_methods() {
        init.function(native(function), js_string!(name), length);
    }
    let wrapper = init.build();
    // #1915: element wrappers inherit from `HTMLElement.prototype`, which itself
    // inherits from `Element.prototype`, so both instanceof checks work.
    // WHATWG DOM §4.9: `attachShadow`/`shadowRoot` belong to Element only, `host`
    // belongs to ShadowRoot only. The shared wrapper table installs them on every
    // node, so remove the ones the node kind must not expose.
    let node_id = with_context_host(context, |host| host.node_for_handle(handle))
        .and_then(|result| result.ok());
    let is_element = node_id
        .and_then(|id| {
            with_context_host(context, |host| {
                host.document
                    .try_node(id)
                    .map(|node| matches!(node.kind, megi_core::NodeKind::Element(_)))
            })
            .flatten()
        })
        .unwrap_or(false);
    let is_shadow_root = node_id
        .and_then(|id| with_context_host(context, |host| host.shadow_hosts.contains_key(&id)))
        .unwrap_or(false);
    // `Element.prototype.attachShadow` is the validating JS wrapper installed by the
    // prelude, so the native method must not shadow it as an own property.
    let _ = wrapper.delete_property_or_throw(js_string!("attachShadow"), context);
    if !is_element {
        let _ = wrapper.delete_property_or_throw(js_string!("shadowRoot"), context);
        // WHATWG DOM §4.9: `tagName` and `localName` are `Element` attributes, so a
        // Text/Comment/Doctype/Fragment/Document wrapper must not answer them at all
        // (`typeof textNode.tagName === "undefined"`), not with an empty string.
        for name in ["tagName", "localName"] {
            let _ = wrapper.delete_property_or_throw(js_string!(name), context);
        }
    }
    // CSSOM §3.1: `adoptedStyleSheets` belongs to ShadowRoot (the document exposes
    // its own copy on the `document` object), so element/text wrappers must not
    // inherit it through the shared wrapper table.
    if !is_shadow_root {
        let _ = wrapper.delete_property_or_throw(js_string!("adoptedStyleSheets"), context);
    }
    // WHATWG DOM §4.2.6/§4.2.7: `ParentNode` and `NonDocumentTypeChildNode` are interface
    // mixins, so the kinds that do not implement them must answer `undefined` instead of
    // inheriting the flat table (`text.children` and `document.nextElementSibling` are not
    // part of their interface in a browser).
    let (implements_parent_node, implements_child_node_siblings) = node_id
        .and_then(|id| {
            with_context_host(context, |host| {
                host.document.try_node(id).map(|node| match node.kind {
                    // A shadow root is a `DocumentFragment` in this engine, and it does
                    // implement `ParentNode`.
                    megi_core::NodeKind::Element(_) | megi_core::NodeKind::DocumentFragment => {
                        (true, true)
                    }
                    // `CharacterData` (Text, Comment, ProcessingInstruction) implements
                    // `NonDocumentTypeChildNode` only.
                    megi_core::NodeKind::Text(_)
                    | megi_core::NodeKind::Comment(_)
                    | megi_core::NodeKind::ProcessingInstruction { .. } => (false, true),
                    megi_core::NodeKind::Document | megi_core::NodeKind::Doctype { .. } => {
                        (false, false)
                    }
                })
            })
            .flatten()
        })
        .unwrap_or((false, false));
    if !implements_parent_node {
        for name in [
            "children",
            "firstElementChild",
            "lastElementChild",
            "childElementCount",
        ] {
            let _ = wrapper.delete_property_or_throw(js_string!(name), context);
        }
    }
    if !implements_child_node_siblings {
        for name in ["nextElementSibling", "previousElementSibling"] {
            let _ = wrapper.delete_property_or_throw(js_string!(name), context);
        }
    }
    // WHATWG DOM §4.9: element-only accessors must not leak to text/comment/document
    // wrappers through HTMLElement.prototype. Non-element wrappers inherit Node.prototype.
    // WHATWG HTML §4.11.2: `<slot>` instances inherit from HTMLSlotElement.
    let element_name = node_id.and_then(|id| {
        with_context_host(context, |host| {
            host.document
                .try_node(id)
                .and_then(|node| node.as_element())
                .map(|element| element.local_name.clone())
        })
        .flatten()
    });
    // WHATWG HTML §4.11.3: `content` is the readonly template-contents `DocumentFragment`
    // of `HTMLTemplateElement` only. The flat table installs it on every wrapper, so any
    // other element got a getter-only `content`: `meta.content = "…"` threw
    // `TypeError: cannot set non-writable property: content` inside strict-mode modules
    // (GitHub's `react-core` writes `n.content = e`), while browsers treat
    // `div.content = "…"` as an ordinary expando.
    let is_template_element = element_name.as_deref() == Some("template");
    if !is_template_element {
        let _ = wrapper.delete_property_or_throw(js_string!("content"), context);
    }
    let is_text = node_id
        .and_then(|id| {
            with_context_host(context, |host| {
                host.document
                    .try_node(id)
                    .is_some_and(|node| matches!(node.kind, megi_core::NodeKind::Text(_)))
            })
        })
        .unwrap_or(false);
    // WHATWG HTML §2.6.5: `<a>` and `<area>` mix in `HTMLHyperlinkElementUtils`, whose
    // members are projections of the parsed `href` URL. The flat table installs `href`
    // on every wrapper, so the mixin is added per instance here; SVG's `<a>` is excluded
    // by the namespace test inside `is_hyperlink`.
    if node_id.is_some_and(|id| hyperlink::is_hyperlink(context, id)) {
        hyperlink::install(context, &wrapper)?;
    }
    // WHATWG HTML §4.12.1: `HTMLScriptElement`'s content attributes are installed only on
    // `<script>` wrappers. A script-created script is configured through them
    // (`s.type = 'module'; s.async = false`), and the flat table must not leak `.type` or
    // `.defer` onto every `<div>`.
    // WHATWG HTML §4.8.4: `naturalWidth`/`naturalHeight` are read-only and exist on
    // `<img>` only; the table they read is installed by the render once it has decoded
    // the resource.
    if element_name.as_deref() == Some("img") {
        crate::runtime::image_element::install_natural_size(context, &wrapper)?;
    }
    if element_name.as_deref() == Some("script") {
        for (name, kind) in crate::runtime::SCRIPT_ACCESSORS {
            let (get, set): AccessorPair = crate::runtime::accessor_functions(kind);
            let get = accessor_fn(context, get);
            let set = set.map(|set| accessor_fn(context, set));
            let _ = wrapper.define_property_or_throw(
                js_string!(name),
                PropertyDescriptor::builder()
                    .get(get)
                    .maybe_set(set)
                    .enumerable(false)
                    .configurable(true)
                    .build(),
                context,
            );
        }
    }
    let prototype_name = crate::runtime::node_prototypes::interface_prototype_name(
        is_shadow_root,
        element_name.as_deref(),
        is_text,
    );
    if let Some(prototype) =
        crate::runtime::node_prototypes::resolve_interface_prototype(context, &prototype_name)
    {
        let _ = wrapper.set_prototype(Some(prototype));
    }
    if let Some(cache) = &cache {
        let _ = cache.set(
            js_string!(handle.to_string()),
            JsValue::from(wrapper.clone()),
            false,
            context,
        );
    }
    Ok(JsValue::from(wrapper))
}

/// Wraps a node id from the current host, if it still resolves.
pub(crate) fn wrap_node(context: &mut Context, node_id: NodeId) -> JsResult<JsValue> {
    let handle = with_context_host(context, |host| host.handle_for(node_id))
        .ok_or_else(|| js_error("no active JavaScript host"))?
        .map_err(js_error)?;
    node_wrapper(context, handle)
}

/// Extracts the side-table handle stored on `this`.
pub(crate) fn this_handle(this: &JsValue, context: &mut Context) -> JsResult<u32> {
    let object = this
        .as_object()
        .ok_or_else(|| js_error("DOM method called with a non-object receiver"))?;
    let value = object
        .get(js_string!("__megi_node"), context)
        .map_err(|error| js_error(error.to_string()))?;
    value
        .as_number()
        .filter(|number| *number >= 0.0 && *number <= u32::MAX as f64 && number.fract() == 0.0)
        .map(|number| number as u32)
        .ok_or_else(|| js_error("invalid DOM node handle"))
}

/// Resolves the receiver to a live node id (typed error on stale handles).
pub(crate) fn this_node(this: &JsValue, context: &mut Context) -> JsResult<NodeId> {
    let handle = this_handle(this, context)?;
    with_context_host(context, |host| host.node_for_handle(handle))
        .ok_or_else(|| js_error("no active JavaScript host"))?
        .map_err(js_error)
}

pub(crate) fn js_error(message: impl Into<String>) -> BoaError {
    JsNativeError::typ().with_message(message.into()).into()
}

/// `SyntaxError` for the DOM APIs that validate an enumerated string argument (#653).
pub(crate) fn syntax_error(message: impl Into<String>) -> BoaError {
    JsNativeError::syntax().with_message(message.into()).into()
}

/// `RangeError` for bounded host resource limits (such as `MAX_OBSERVERS`).
pub(crate) fn range_error(message: impl Into<String>) -> BoaError {
    JsNativeError::range().with_message(message.into()).into()
}

/// The four `insertAdjacent*` positions, after ASCII-lowercasing (#653).
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum AdjacentPosition {
    BeforeBegin,
    AfterBegin,
    BeforeEnd,
    AfterEnd,
}

impl AdjacentPosition {
    pub(crate) fn parse(position: &str) -> Option<Self> {
        match position {
            "beforebegin" => Some(Self::BeforeBegin),
            "afterbegin" => Some(Self::AfterBegin),
            "beforeend" => Some(Self::BeforeEnd),
            "afterend" => Some(Self::AfterEnd),
            _ => None,
        }
    }
}

pub(crate) fn arg_string(
    args: &[JsValue],
    index: usize,
    context: &mut Context,
) -> JsResult<String> {
    let value = args.get(index).cloned().unwrap_or_else(JsValue::undefined);
    value
        .to_string(context)
        .map(|text| text.to_std_string_escaped())
        .map_err(|error| js_error(error.to_string()))
}

pub(crate) fn wrap_optional(context: &mut Context, node: Option<NodeId>) -> JsResult<JsValue> {
    node.map_or(Ok(JsValue::null()), |node| wrap_node(context, node))
}

pub(crate) fn wrap_list(context: &mut Context, nodes: Vec<NodeId>) -> JsResult<JsValue> {
    let array = boa_engine::object::builtins::JsArray::from_iter([], context);
    for node in nodes {
        array
            .push(wrap_node(context, node)?, context)
            .map_err(|error| js_error(error.to_string()))?;
    }
    Ok(JsValue::from(array))
}
