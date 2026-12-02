use super::*;

// Custom element reaction machinery (WHATWG HTML §4.13.5): the element queue, the
// upgrade algorithm and the insertion/removal/attribute-change hooks that feed it.
// Split out of `node_methods::mutations` so each module stays small.

/// Upper bound on queued reactions: a page that re-enters the queue from inside a
/// callback cannot grow it without bound.
const MAX_CUSTOM_ELEMENT_REACTIONS: usize = 4096;

/// Returns the registered definition whose local name is `local_name` (autonomous
/// definitions match their own name, customized built-ins match their `extends`).
fn definition_for(
    host: &crate::host::Host,
    local_name: &str,
    is_hint: Option<&str>,
) -> Option<String> {
    // WHATWG HTML §4.13.5: an `is` value names the customized built-in definition
    // outright, so it wins over the local-name scan.
    if let Some(is) = is_hint
        && host.custom_elements.contains_key(is)
        && host
            .custom_element_extends
            .get(is)
            .is_some_and(|extends| extends == local_name)
    {
        return Some(is.to_owned());
    }
    host.custom_elements
        .keys()
        .find(|name| match host.custom_element_extends.get(*name) {
            Some(extends) => extends == local_name,
            None => name.as_str() == local_name,
        })
        .cloned()
}

/// True when `node` is in a document tree (DOM §4.4 "shadow-including root" is the
/// document): the ancestors walk reaches the document root.
pub(crate) fn is_connected(context: &mut Context, node: NodeId) -> bool {
    with_context_host(context, |host| {
        let root = host.document.root();
        node == root
            || host
                .document
                .ancestors(node)
                .any(|ancestor| ancestor == root)
    })
    .unwrap_or(false)
}

/// `Node.isConnected` getter (DOM §4.4): true when the node's shadow-including root is a
/// document. Pages gate their first paint on it (`if (!element.isConnected) return`), so a
/// missing getter (`undefined`, hence falsy) silently skips their reveal.
pub(crate) fn node_accessor_is_connected(
    this: &JsValue,
    _args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    let node = this_node(this, context)?;
    Ok(JsValue::from(is_connected(context, node)))
}

fn enqueue(context: &mut Context, reaction: crate::host::CustomElementReaction) {
    let dropped = with_context_host(context, |host| {
        if host.custom_element_reactions.len() >= MAX_CUSTOM_ELEMENT_REACTIONS {
            if !host.custom_element_queue_warned {
                host.custom_element_queue_warned = true;
                host.push_console(ConsoleEntry {
                    level: "warn".to_string(),
                    message: format!(
                        "custom element reaction queue is full ({MAX_CUSTOM_ELEMENT_REACTIONS}); further reactions dropped"
                    ),
                });
            }
            return true;
        }
        host.custom_element_reactions.push_back(reaction);
        false
    });
    let _ = dropped;
}

/// Queues `connectedCallback` for an upgraded, connected element (WHATWG HTML §4.13.5:
/// the upgrade algorithm and the insertion steps both enqueue it).
pub(crate) fn enqueue_connected(context: &mut Context, node: NodeId) {
    let upgraded = with_context_host(context, |host| {
        host.custom_element_upgraded.contains_key(&node)
    })
    .unwrap_or(false);
    if upgraded && is_connected(context, node) {
        enqueue(context, crate::host::CustomElementReaction::Connected(node));
    }
}

/// Upgrades `node` if a definition matches and it is not upgraded yet; returns whether a
/// construction happened. WHATWG HTML §4.13.5 "upgrade an element": the constructor
/// returns the incumbent wrapper and a successful upgrade enqueues `connectedCallback`.
pub(crate) fn try_upgrade(context: &mut Context, node: NodeId) -> bool {
    try_upgrade_with(context, node, None)
}

/// `try_upgrade` with an explicit `is` hint from `createElementNS(namespace, name, { is })`.
pub(crate) fn try_upgrade_with(context: &mut Context, node: NodeId, is_hint: Option<&str>) -> bool {
    let name = with_context_host(context, |host| {
        if host.custom_element_upgraded.contains_key(&node) {
            return None;
        }
        let local_name = host
            .document
            .try_node(node)
            .and_then(|node| node.as_element().map(|element| element.local_name.clone()))?;
        let name = definition_for(host, &local_name, is_hint)?;
        host.custom_element_upgraded.insert(node, name.clone());
        host.custom_element_upgrade_target = Some(node);
        Some(name)
    })
    .flatten();
    let Some(name) = name else {
        return false;
    };
    let handle =
        with_context_host(context, |host| host.custom_elements.get(&name).copied()).flatten();
    let Some(handle) = handle else {
        return false;
    };
    let constructor = context
        .global_object()
        .get(js_string!(format!("__megi_ce_{handle}")), context)
        .ok()
        .and_then(|value| value.as_callable());
    // The definition name is visible to the `HTMLElement` constructor so it can validate
    // `extends` (WHATWG HTML §3.2.3) while `super()` hands back the incumbent wrapper.
    with_context_host(context, |host| {
        host.custom_element_construction = Some(name.clone());
    });
    let constructed: Result<(), boa_engine::JsError> = match constructor {
        Some(constructor) => {
            let constructed = constructor.construct(&[], Some(&constructor), context);
            let is_element = constructed
                .as_ref()
                .ok()
                .and_then(|value| value.get(js_string!("nodeType"), context).ok())
                .and_then(|node_type| node_type.as_number())
                .is_some();
            if is_element {
                Ok(())
            } else {
                // Legacy limb for plain function constructors (`function Card() {
                // this._root = this.attachShadow(...) }`): `construct` runs the body against
                // a fresh object, so call it with the incumbent wrapper as `this` instead
                // (#1541, `custom_elements_tests`). A class constructor throws here, which
                // is what makes the WHATWG HTML §4.13.5 failure below reachable.
                let legacy = crate::runtime::node_wrappers::wrap_node(context, node)
                    .map_err(|error| js_error(error.to_string()))
                    .and_then(|wrapper| constructor.call(&wrapper, &[], context));
                match legacy {
                    Ok(_) => Ok(()),
                    Err(_) => Err(boa_engine::JsNativeError::typ()
                        .with_message("custom element constructor did not return an element")
                        .into()),
                }
            }
        }
        None => Ok(()),
    };
    with_context_host(context, |host| {
        host.custom_element_construction = None;
        host.custom_element_upgrade_target = None;
    });
    if let Err(error) = constructed {
        // WHATWG HTML §4.13.5: construction errors are reported, never propagated, and
        // the element stays unupgraded so a later insertion may retry the upgrade.
        with_context_host(context, |host| {
            host.custom_element_upgraded.remove(&node);
        });
        let _ = crate::events::report_uncaught(context, &error.to_string(), "<custom element>");
        return false;
    }
    enqueue_connected(context, node);
    true
}

/// Insertion steps (WHATWG HTML §4.13.5 + DOM §4.2 "insert"): upgrade every custom
/// element in the inserted subtree and queue `connectedCallback` for the ones that are
/// now connected. `parent_connected` is measured before the insertion.
pub(crate) fn notify_subtree_connected(
    context: &mut Context,
    node: NodeId,
    parent_connected: bool,
) {
    if !parent_connected {
        return;
    }
    let nodes = with_context_host(context, |host| {
        host.document
            .descendants_inclusive(node)
            .collect::<Vec<_>>()
    })
    .unwrap_or_default();
    let mut upgraded_any = false;
    for candidate in nodes {
        if try_upgrade(context, candidate) {
            upgraded_any = true;
        } else {
            enqueue_connected(context, candidate);
        }
    }
    let _ = upgraded_any;
    // WHATWG HTML §4.12.1: the insertion steps also "prepare" any `<script>` in the subtree
    // that became connected and was not already started.
    crate::runtime::enqueue_inserted_scripts(context, node, true);
}

/// Removal steps: queue `disconnectedCallback` for every upgraded custom element of the
/// removed subtree, in reverse shadow-including tree order (WHATWG HTML §4.13.5).
pub(crate) fn notify_subtree_disconnected(
    context: &mut Context,
    node: NodeId,
    was_connected: bool,
) {
    if !was_connected {
        return;
    }
    let nodes = with_context_host(context, |host| {
        let mut nodes = host
            .document
            .descendants_inclusive(node)
            .collect::<Vec<_>>();
        nodes.reverse();
        nodes.retain(|candidate| host.custom_element_upgraded.contains_key(candidate));
        nodes
    })
    .unwrap_or_default();
    for candidate in nodes {
        enqueue(
            context,
            crate::host::CustomElementReaction::Disconnected(candidate),
        );
    }
}

/// Attribute changes: queue `attributeChangedCallback` when the definition observes the
/// attribute (WHATWG HTML §4.13.5 step 5; DOM §4.9.1 passes `null` for absent values).
pub(crate) fn notify_attribute_changed(
    context: &mut Context,
    node: NodeId,
    name: &str,
    old: Option<String>,
    value: Option<String>,
) {
    let observed = with_context_host(context, |host| {
        let Some(definition) = host.custom_element_upgraded.get(&node) else {
            return false;
        };
        host.custom_element_observed
            .get(definition)
            .is_some_and(|list| list.iter().any(|attribute| attribute == name))
    })
    .unwrap_or(false);
    if !observed {
        return;
    }
    enqueue(
        context,
        crate::host::CustomElementReaction::AttributeChanged {
            node,
            name: name.to_owned(),
            old,
            value,
        },
    );
}

/// Drains the reaction queue at the outermost mutation boundary. A callback that mutates
/// the DOM only enqueues (nested calls return immediately), so reactions never re-enter
/// the DOM operation that produced them (WHATWG HTML §4.13.5 "invoke custom element
/// reactions": the queue is drained after the operation, not inside it).
pub(crate) fn flush_custom_elements(context: &mut Context) -> JsResult<()> {
    let nested = with_context_host(context, |host| {
        let depth = host.custom_element_reaction_depth;
        if depth == 0 {
            host.custom_element_reaction_depth = 1;
        }
        depth > 0
    })
    .unwrap_or(true);
    if nested {
        // A callback mutated the DOM: the owning flush drains the queue afterwards, so
        // this call must not claim the depth it did not take.
        return Ok(());
    }
    let mut failure: Option<boa_engine::JsError> = None;
    loop {
        let reaction =
            with_context_host(context, |host| host.custom_element_reactions.pop_front()).flatten();
        let Some(reaction) = reaction else {
            break;
        };
        if let Err(error) = invoke_reaction(context, reaction)
            && failure.is_none()
        {
            failure = Some(error);
        }
    }
    let _ = with_context_host(context, |host| {
        host.custom_element_reaction_depth = 0;
    });
    match failure {
        Some(error) => Err(error),
        None => Ok(()),
    }
}

/// Attribute mutation hook (WHATWG HTML §4.13.5 step 5): queue `attributeChangedCallback`
/// for the upgraded elements whose definition observes `name`, then drain the queue so the
/// callback runs after the DOM change is observable (never inside it).
pub(crate) fn after_attribute_change(
    context: &mut Context,
    node: NodeId,
    name: &str,
    old: Option<String>,
    value: Option<String>,
) -> JsResult<()> {
    notify_attribute_changed(context, node, name, old, value);
    flush_custom_elements(context)
}

fn invoke_reaction(
    context: &mut Context,
    reaction: crate::host::CustomElementReaction,
) -> JsResult<()> {
    match reaction {
        crate::host::CustomElementReaction::Connected(node) => {
            run_callback(context, node, "connectedCallback", Vec::new())
        }
        crate::host::CustomElementReaction::Disconnected(node) => {
            run_callback(context, node, "disconnectedCallback", Vec::new())
        }
        crate::host::CustomElementReaction::AttributeChanged {
            node,
            name,
            old,
            value,
        } => run_callback(
            context,
            node,
            "attributeChangedCallback",
            vec![
                JsValue::from(js_string!(name)),
                old.map_or_else(JsValue::null, |value| JsValue::from(js_string!(value))),
                value.map_or_else(JsValue::null, |value| JsValue::from(js_string!(value))),
            ],
        ),
    }
}

fn run_callback(
    context: &mut Context,
    node: NodeId,
    callback_name: &str,
    args: Vec<JsValue>,
) -> JsResult<()> {
    let wrapper = wrap_node(context, node)?;
    let Some(object) = wrapper.as_object() else {
        return Ok(());
    };
    let callback = object
        .get(js_string!(callback_name), context)
        .map_err(|error| js_error(error.to_string()))?;
    let Some(callback) = callback.as_callable() else {
        return Ok(());
    };
    if let Err(error) = callback.call(&wrapper, &args, context) {
        // WHATWG HTML §4.13.5 "invoke custom element reactions": the exception is
        // reported (window `error` event + console) instead of failing the mutation.
        let message = error.to_string();
        crate::events::report_uncaught(context, &message, "<custom element>")
            .map_err(|error| js_error(error.to_string()))?;
    }
    Ok(())
}
