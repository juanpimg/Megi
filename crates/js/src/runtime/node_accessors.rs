use super::*;

// ---------------------------------------------------------------------------
// Node accessors
// ---------------------------------------------------------------------------

pub(crate) fn node_tag_name(
    this: &JsValue,
    _args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    let node_id = this_node(this, context)?;
    let name = with_context_host(context, |host| {
        host.document.try_node(node_id).and_then(|node| {
            node.as_element()
                .map(|element| element.local_name.to_ascii_uppercase())
        })
    })
    .flatten()
    .unwrap_or_default();
    Ok(JsValue::from(js_string!(name)))
}

/// DOM §4.5: `Element.namespaceURI`, `localName` and `prefix` (#1939).
pub(crate) fn node_namespace_uri(
    this: &JsValue,
    _args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    let node_id = this_node(this, context)?;
    let uri = with_context_host(context, |host| {
        host.document
            .try_node(node_id)
            .and_then(|node| node.as_element())
            .and_then(|element| element.namespace.uri())
            .map(str::to_owned)
    })
    .flatten();
    wrap_optional_string(context, uri)
}

pub(crate) fn node_local_name(
    this: &JsValue,
    _args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    let node_id = this_node(this, context)?;
    let name = with_context_host(context, |host| {
        host.document
            .try_node(node_id)
            .and_then(|node| node.as_element())
            .map(|element| element.local_name.clone())
    })
    .flatten()
    .unwrap_or_default();
    Ok(JsValue::from(js_string!(name)))
}

pub(crate) fn node_prefix(
    this: &JsValue,
    _args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    let node_id = this_node(this, context)?;
    let prefix = with_context_host(context, |host| {
        host.document
            .try_node(node_id)
            .and_then(|node| node.as_element())
            .and_then(|element| element.prefix.clone())
    })
    .flatten();
    wrap_optional_string(context, prefix)
}

fn wrap_optional_string(_context: &mut Context, value: Option<String>) -> JsResult<JsValue> {
    match value {
        Some(value) => Ok(JsValue::from(js_string!(value))),
        None => Ok(JsValue::null()),
    }
}

pub(crate) fn node_id_get(
    this: &JsValue,
    _args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    let node_id = this_node(this, context)?;
    let id = with_context_host(context, |host| {
        host.document
            .try_node(node_id)
            .and_then(|node| {
                node.as_element()
                    .and_then(|element| element.get_attribute("id"))
            })
            .map(str::to_owned)
    })
    .flatten()
    .unwrap_or_default();
    Ok(JsValue::from(js_string!(id)))
}

pub(crate) fn node_id_set(
    this: &JsValue,
    args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    let node_id = this_node(this, context)?;
    let value = arg_string(args, 0, context)?;
    with_context_host(context, |host| {
        if let Some(element) = host
            .document
            .try_node_mut(node_id)
            .and_then(|node| node.as_element_mut())
        {
            element.set_attribute(DomAttribute::new("id", value), true);
        }
    });
    Ok(JsValue::undefined())
}

pub(crate) fn node_class_get(
    this: &JsValue,
    _args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    let node_id = this_node(this, context)?;
    let class = with_context_host(context, |host| {
        host.document
            .try_node(node_id)
            .and_then(|node| {
                node.as_element()
                    .and_then(|element| element.get_attribute("class"))
            })
            .map(str::to_owned)
    })
    .flatten()
    .unwrap_or_default();
    Ok(JsValue::from(js_string!(class)))
}

pub(crate) fn node_class_set(
    this: &JsValue,
    args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    let node_id = this_node(this, context)?;
    let value = arg_string(args, 0, context)?;
    with_context_host(context, |host| {
        if let Some(element) = host
            .document
            .try_node_mut(node_id)
            .and_then(|node| node.as_element_mut())
        {
            element.set_attribute(DomAttribute::new("class", value), true);
        }
    });
    Ok(JsValue::undefined())
}

pub(crate) fn node_text_content_get(
    this: &JsValue,
    _args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    let node_id = this_node(this, context)?;
    let text = with_context_host(context, |host| {
        // #1943: for CharacterData nodes (Text/Comment), textContent is the data.
        // The core `text_content` helper only special-cases Text; mirror DOM §4.4
        // here so Comment nodes expose their data without changing core semantics
        // for element subtree traversal.
        host.document
            .try_node(node_id)
            .and_then(|node| match &node.kind {
                megi_core::NodeKind::Text(data) | megi_core::NodeKind::Comment(data) => {
                    Some(data.clone())
                }
                _ => None,
            })
            .unwrap_or_else(|| host.document.text_content(node_id))
    })
    .unwrap_or_default();
    Ok(JsValue::from(js_string!(text)))
}

/// Returns the `data` of a CharacterData node (Text/Comment), or `None` for other node
/// kinds. Used by both `nodeValue` and `data` accessors (#1943, DOM §4.4).
fn character_data(node: &megi_core::Node) -> Option<&str> {
    match &node.kind {
        megi_core::NodeKind::Text(data) | megi_core::NodeKind::Comment(data) => Some(data),
        megi_core::NodeKind::ProcessingInstruction { data, .. } => Some(data),
        _ => None,
    }
}

pub(crate) fn node_value_data_get(
    this: &JsValue,
    _args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    let node_id = this_node(this, context)?;
    let value = with_context_host(context, |host| {
        host.document
            .try_node(node_id)
            .and_then(character_data)
            .map(str::to_owned)
    })
    .flatten();
    // DOM §4.4: nodeValue is null for nodes that are not CharacterData (except Attr).
    Ok(match value {
        Some(data) => JsValue::from(js_string!(data)),
        None => JsValue::null(),
    })
}

pub(crate) fn node_value_data_set(
    this: &JsValue,
    args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    let node_id = this_node(this, context)?;
    let value = arg_string(args, 0, context)?;
    let is_character_data = with_context_host(context, |host| {
        host.document
            .try_node(node_id)
            .is_some_and(|node| character_data(node).is_some())
    })
    .unwrap_or(false);
    if is_character_data {
        let result = with_context_host(context, |host| {
            host.document.set_text_content(node_id, &value)
        });
        match result {
            Some(Ok(())) => {
                note_mutation(MutationKind::CharacterData, node_id, None, None, context);
            }
            Some(Err(error)) => return Err(js_error(error.to_string())),
            None => return Err(js_error("no active JavaScript host")),
        }
    }
    // Setting nodeValue on a non-CharacterData node is a no-op (DOM §4.4).
    Ok(JsValue::undefined())
}

pub(crate) fn node_text_content_set(
    this: &JsValue,
    args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    let node_id = this_node(this, context)?;
    let text = arg_string(args, 0, context)?;
    let result = with_context_host(context, |host| {
        host.document.set_text_content(node_id, &text)
    });
    match result {
        Some(Ok(())) => {
            note_mutation(MutationKind::CharacterData, node_id, None, None, context);
            Ok(JsValue::undefined())
        }
        Some(Err(error)) => Err(js_error(error.to_string())),
        None => Err(js_error("no active JavaScript host")),
    }
}

pub(crate) fn node_inner_html_get(
    this: &JsValue,
    _args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    let node_id = this_node(this, context)?;
    let html = with_context_host(context, |host| {
        megi_html::serialize_fragment(&host.document, node_id)
    })
    .unwrap_or_default();
    Ok(JsValue::from(js_string!(html)))
}

pub(crate) fn node_inner_html_set(
    this: &JsValue,
    args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    let node_id = this_node(this, context)?;
    let html_text = arg_string(args, 0, context)?;
    let result = with_context_host(context, |host| {
        if !charge_document_parse(host, html_text.len(), "innerHTML assignment") {
            return Ok(());
        }
        let options = megi_html::ParseOptions {
            max_nodes: host.max_document_write_nodes,
            ..megi_html::ParseOptions::default()
        };
        megi_html::set_inner_html_with_options(&mut host.document, node_id, &html_text, &options)
            .map(|_| {
                host.record_mutation(MutationRecord {
                    kind: MutationKind::ChildList,
                    target: node_id,
                    name: None,
                    old_value: None,
                    added: Vec::new(),
                    removed: Vec::new(),
                });
            })
            .map_err(|error| error.to_string())
    });
    match result {
        Some(Ok(())) => Ok(JsValue::undefined()),
        Some(Err(message)) => Err(js_error(message)),
        None => Err(js_error("no active JavaScript host")),
    }
}

pub(crate) fn node_outer_html_get(
    this: &JsValue,
    _args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    let node_id = this_node(this, context)?;
    let html = with_context_host(context, |host| {
        megi_html::serialize_outer_html(&host.document, node_id)
    })
    .unwrap_or_default();
    Ok(JsValue::from(js_string!(html)))
}

pub(crate) fn node_outer_html_set(
    this: &JsValue,
    args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    let node_id = this_node(this, context)?;
    let html_text = arg_string(args, 0, context)?;
    let result = with_context_host(context, |host| {
        if !charge_document_parse(host, html_text.len(), "outerHTML assignment") {
            return Ok(());
        }
        let parent = host.document.try_node(node_id).and_then(|node| node.parent);
        let options = megi_html::ParseOptions {
            max_nodes: host.max_document_write_nodes,
            ..megi_html::ParseOptions::default()
        };
        megi_html::set_outer_html_with_options(&mut host.document, node_id, &html_text, &options)
            .map(|_| {
                if let Some(parent) = parent {
                    host.record_mutation(MutationRecord {
                        kind: MutationKind::ChildList,
                        target: parent,
                        name: None,
                        old_value: None,
                        added: Vec::new(),
                        removed: Vec::new(),
                    });
                }
            })
            .map_err(|error| error.to_string())
    });
    match result {
        Some(Ok(())) => Ok(JsValue::undefined()),
        Some(Err(message)) => Err(js_error(message)),
        None => Err(js_error("no active JavaScript host")),
    }
}

pub(crate) fn node_children(
    this: &JsValue,
    _args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    let node_id = this_node(this, context)?;
    let children = with_context_host(context, |host| {
        host.document
            .children(node_id)
            .filter(|child| {
                host.document
                    .try_node(*child)
                    .is_some_and(|node| node.as_element().is_some())
            })
            .collect::<Vec<_>>()
    })
    .unwrap_or_default();
    node_list(context, children)
}

pub(crate) fn node_parent_node(
    this: &JsValue,
    _args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    let node_id = this_node(this, context)?;
    let parent = with_context_host(context, |host| {
        host.document.try_node(node_id).and_then(|node| node.parent)
    });
    wrap_optional(context, parent.flatten())
}

/// DOM §4.4 `Node.ownerDocument`: the node document, or `null` when the node *is* a
/// document. Pages start most of their work with `this.ownerDocument.getElementById(…)`,
/// so a missing getter turns every such call into a `TypeError`.
pub(crate) fn node_first_child(
    this: &JsValue,
    _args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    let node_id = this_node(this, context)?;
    let child = with_context_host(context, |host| {
        host.document
            .try_node(node_id)
            .and_then(|node| node.first_child)
    });
    wrap_optional(context, child.flatten())
}

pub(crate) fn node_last_child(
    this: &JsValue,
    _args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    let node_id = this_node(this, context)?;
    let child = with_context_host(context, |host| {
        host.document
            .try_node(node_id)
            .and_then(|node| node.last_child)
    });
    wrap_optional(context, child.flatten())
}

pub(crate) fn node_previous_sibling(
    this: &JsValue,
    _args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    let node_id = this_node(this, context)?;
    let sibling = with_context_host(context, |host| {
        host.document
            .try_node(node_id)
            .and_then(|node| node.prev_sibling)
    });
    wrap_optional(context, sibling.flatten())
}

pub(crate) fn node_next_sibling(
    this: &JsValue,
    _args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    let node_id = this_node(this, context)?;
    let sibling = with_context_host(context, |host| {
        host.document
            .try_node(node_id)
            .and_then(|node| node.next_sibling)
    });
    wrap_optional(context, sibling.flatten())
}

pub(crate) fn node_style_get(
    this: &JsValue,
    _args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    let handle = this_handle(this, context)?;
    Ok(style_object(context, handle))
}

pub(crate) fn node_style_set(
    this: &JsValue,
    args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    // `element.style = "color: red"` replaces the inline style attribute.
    let node_id = this_node(this, context)?;
    let value = arg_string(args, 0, context)?;
    with_context_host(context, |host| {
        if let Some(element) = host
            .document
            .try_node_mut(node_id)
            .and_then(|node| node.as_element_mut())
        {
            element.set_attribute(DomAttribute::new("style", value), true);
        }
    });
    Ok(JsValue::undefined())
}

pub(crate) fn node_class_list_get(
    this: &JsValue,
    _args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    let handle = this_handle(this, context)?;
    Ok(class_list_object(context, handle))
}

// ---------------------------------------------------------------------------
