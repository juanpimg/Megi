use super::*;

pub(crate) fn boolean_attribute_get(
    this: &JsValue,
    name: &str,
    context: &mut Context,
) -> JsResult<JsValue> {
    let node_id = this_node(this, context)?;
    let present = with_context_host(context, |host| {
        host.document
            .try_node(node_id)
            .and_then(|node| node.as_element())
            .is_some_and(|element| element.get_attribute(name).is_some())
    })
    .unwrap_or(false);
    Ok(JsValue::from(present))
}

pub(crate) fn boolean_attribute_set(
    this: &JsValue,
    name: &str,
    args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    let node_id = this_node(this, context)?;
    let enabled = args.first().is_some_and(JsValue::to_boolean);
    let result = with_context_host(context, |host| {
        let element = host
            .document
            .try_node_mut(node_id)
            .and_then(|node| node.as_element_mut())
            .ok_or_else(|| "node is not an element".to_string())?;
        if enabled {
            element.set_attribute(DomAttribute::new(name, ""), true);
        } else {
            element.remove_attribute(name);
        }
        Ok::<(), String>(())
    });
    match result {
        Some(Ok(())) => Ok(JsValue::undefined()),
        Some(Err(message)) => Err(js_error(message)),
        None => Err(js_error("no active JavaScript host")),
    }
}

pub(crate) fn node_open_get(
    this: &JsValue,
    _args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    boolean_attribute_get(this, "open", context)
}

pub(crate) fn node_open_set(
    this: &JsValue,
    args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    boolean_attribute_set(this, "open", args, context)
}

pub(crate) fn node_checked_get(
    this: &JsValue,
    _args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    let node_id = this_node(this, context)?;
    if let Some(idl) =
        with_context_host(context, |host| host.idl_checked.get(&node_id).copied()).flatten()
    {
        return Ok(JsValue::from(idl));
    }
    boolean_attribute_get(this, "checked", context)
}

pub(crate) fn node_checked_set(
    this: &JsValue,
    args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    let node_id = this_node(this, context)?;
    let checked = args.first().is_some_and(|value| value.to_boolean());
    with_context_host(context, |host| {
        host.idl_checked.insert(node_id, checked);
        if !host.initial_control_checked.contains_key(&node_id) {
            let initial = host
                .document
                .try_node(node_id)
                .and_then(|n| n.as_element())
                .is_some_and(|el| el.get_attribute("checked").is_some());
            host.initial_control_checked.insert(node_id, initial);
        }
    });
    Ok(JsValue::undefined())
}

pub(crate) fn node_disabled_get(
    this: &JsValue,
    _args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    boolean_attribute_get(this, "disabled", context)
}

pub(crate) fn node_disabled_set(
    this: &JsValue,
    args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    boolean_attribute_set(this, "disabled", args, context)
}

pub(crate) fn node_selected_get(
    this: &JsValue,
    _args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    boolean_attribute_get(this, "selected", context)
}

pub(crate) fn node_selected_set(
    this: &JsValue,
    args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    let node_id = this_node(this, context)?;
    with_context_host(context, |host| {
        if !host.initial_control_checked.contains_key(&node_id) {
            let initial = host
                .document
                .try_node(node_id)
                .and_then(|n| n.as_element())
                .is_some_and(|el| el.get_attribute("selected").is_some());
            host.initial_control_checked.insert(node_id, initial);
        }
    });
    boolean_attribute_set(this, "selected", args, context)
}

pub(crate) fn node_options(
    this: &JsValue,
    _args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    let node_id = this_node(this, context)?;
    let options: Vec<NodeId> = with_context_host(context, |host| {
        host.document
            .descendants(node_id)
            .filter(|child| {
                host.document
                    .try_node(*child)
                    .and_then(|node| node.as_element())
                    .is_some_and(|element| element.local_name == "option")
            })
            .collect()
    })
    .unwrap_or_default();
    node_list(context, options)
}

pub(crate) fn node_set_attribute(
    this: &JsValue,
    args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    let node_id = this_node(this, context)?;
    let name = attribute_name(node_id, &arg_string(args, 0, context)?, context);
    let value = arg_string(args, 1, context)?;
    reflect_attribute(context, node_id, &name, value)?;
    Ok(JsValue::undefined())
}

/// Writes one content attribute and runs its reactions. `setAttribute` and the reflected
/// DOM setters (`id`, `className`, `style`) share this path, so every write queues the
/// same mutation record (WHATWG DOM §4.3.1) and the same custom-element reaction
/// (WHATWG HTML §4.13.5 step 5) instead of only one of them doing it.
pub(crate) fn reflect_attribute(
    context: &mut Context,
    node_id: NodeId,
    name: &str,
    value: String,
) -> JsResult<()> {
    let old_value = with_context_host(context, |host| {
        host.document
            .try_node(node_id)
            .and_then(|node| node.as_element())
            .and_then(|element| element.get_attribute(name).map(str::to_owned))
    })
    .flatten();
    let result = with_context_host(context, |host| {
        let element = host
            .document
            .try_node_mut(node_id)
            .and_then(|node| node.as_element_mut())
            .ok_or_else(|| "node is not an element".to_string())?;
        element.set_attribute(DomAttribute::new(name, value.clone()), true);
        if matches!(name, "src" | "srcdoc" | "sandbox") {
            invalidate_iframe_state(host, node_id);
        }
        Ok::<(), String>(())
    });
    match result {
        Some(Ok(())) => {
            note_mutation(
                MutationKind::Attributes,
                node_id,
                Some(name.to_owned()),
                old_value.clone(),
                context,
            );
            crate::runtime::custom_elements::after_attribute_change(
                context,
                node_id,
                name,
                old_value,
                Some(value),
            )
        }
        Some(Err(message)) => Err(js_error(message)),
        None => Err(js_error("no active JavaScript host")),
    }
}

pub(crate) fn node_get_attribute(
    this: &JsValue,
    args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    let node_id = this_node(this, context)?;
    let name = attribute_name(node_id, &arg_string(args, 0, context)?, context);
    let value = with_context_host(context, |host| {
        host.document
            .try_node(node_id)
            .and_then(|node| {
                node.as_element()
                    .and_then(|element| element.get_attribute(&name))
            })
            .map(str::to_owned)
    })
    .flatten();
    match value {
        Some(value) => Ok(JsValue::from(js_string!(value))),
        None => Ok(JsValue::null()),
    }
}

pub(crate) fn node_remove_attribute(
    this: &JsValue,
    args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    let node_id = this_node(this, context)?;
    let name = attribute_name(node_id, &arg_string(args, 0, context)?, context);
    let old_value = with_context_host(context, |host| {
        host.document
            .try_node(node_id)
            .and_then(|node| node.as_element())
            .and_then(|element| element.get_attribute(&name).map(str::to_owned))
    })
    .flatten();
    with_context_host(context, |host| {
        if let Some(element) = host
            .document
            .try_node_mut(node_id)
            .and_then(|node| node.as_element_mut())
        {
            // WHATWG DOM §4.9.2: removeAttribute matches the qualified name, so a
            // namespaced attribute like `xlink:href` must be removed by its qualified
            // name rather than by raw `local_name` filtering (#2317).
            element.remove_attribute(&name);
        }
        if matches!(name.as_str(), "src" | "srcdoc" | "sandbox") {
            invalidate_iframe_state(host, node_id);
        }
    });
    let observed_name = name.clone();
    let observed_old = old_value.clone();
    note_mutation(
        MutationKind::Attributes,
        node_id,
        Some(name),
        old_value,
        context,
    );
    crate::runtime::custom_elements::after_attribute_change(
        context,
        node_id,
        &observed_name,
        observed_old,
        None,
    )?;
    Ok(JsValue::undefined())
}

pub(crate) fn node_has_attribute(
    this: &JsValue,
    args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    let node_id = this_node(this, context)?;
    let name = attribute_name(node_id, &arg_string(args, 0, context)?, context);
    let has = with_context_host(context, |host| {
        host.document
            .try_node(node_id)
            .and_then(|node| {
                node.as_element()
                    .and_then(|element| element.get_attribute(&name))
            })
            .is_some()
    })
    .unwrap_or(false);
    Ok(JsValue::from(has))
}

// #1942: Element.toggleAttribute / getAttributeNames / hasAttributes.
pub(crate) fn node_toggle_attribute(
    this: &JsValue,
    args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    let node_id = this_node(this, context)?;
    let name = attribute_name(node_id, &arg_string(args, 0, context)?, context);
    let force = args.get(1).filter(|value| !value.is_undefined());
    let forced = force.map(JsValue::to_boolean);
    let present_before = with_context_host(context, |host| {
        host.document
            .try_node(node_id)
            .and_then(|node| node.as_element())
            .and_then(|element| element.get_attribute(&name).map(str::to_owned))
    })
    .flatten();
    let should_have = forced.unwrap_or(present_before.is_none());
    let old_value = present_before.clone();
    let new_value = if should_have {
        let set_result = with_context_host(context, |host| {
            let element = host
                .document
                .try_node_mut(node_id)
                .and_then(|node| node.as_element_mut())
                .ok_or_else(|| "node is not an element".to_string())?;
            element.set_attribute(DomAttribute::new(name.clone(), String::new()), true);
            Ok::<(), String>(())
        });
        match set_result {
            Some(Ok(())) => Some(String::new()),
            Some(Err(message)) => return Err(js_error(message)),
            None => return Err(js_error("no active JavaScript host")),
        }
    } else {
        with_context_host(context, |host| {
            if let Some(element) = host
                .document
                .try_node_mut(node_id)
                .and_then(|node| node.as_element_mut())
            {
                element.remove_attribute(&name);
            }
        });
        None
    };
    let observed_name = name.clone();
    let observed_old = old_value.clone();
    note_mutation(
        MutationKind::Attributes,
        node_id,
        Some(name),
        old_value,
        context,
    );
    crate::runtime::custom_elements::after_attribute_change(
        context,
        node_id,
        &observed_name,
        observed_old,
        new_value.clone(),
    )?;
    Ok(JsValue::from(new_value.is_some()))
}

pub(crate) fn node_get_attribute_names(
    this: &JsValue,
    _args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    let node_id = this_node(this, context)?;
    let names = with_context_host(context, |host| {
        host.document
            .try_node(node_id)
            .and_then(|node| node.as_element())
            .map(|element| element.attribute_names())
    })
    .flatten()
    .unwrap_or_default();
    let values: Vec<JsValue> = names
        .into_iter()
        .map(|name| JsValue::from(js_string!(name)))
        .collect();
    Ok(JsArray::from_iter(values, context).into())
}

pub(crate) fn node_has_attributes(
    this: &JsValue,
    _args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    let node_id = this_node(this, context)?;
    let has = with_context_host(context, |host| {
        host.document
            .try_node(node_id)
            .and_then(|node| node.as_element())
            .is_some_and(|element| !element.attribute_names().is_empty())
    })
    .unwrap_or(false);
    Ok(JsValue::from(has))
}
