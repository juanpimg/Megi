use super::*;

mod adopted;
mod install;
mod sheet;
mod sheet_api;
mod style_attribute;
mod style_decl;
pub(crate) use adopted::*;
pub(crate) use install::*;
pub(crate) use style_decl::{css_property_name, style_object};

// ---------------------------------------------------------------------------
// CSSOM: element.classList
// ---------------------------------------------------------------------------

/// DOM §7.1: `classList` is a `DOMTokenList`, whose IDL declares both an indexed getter
/// (`item`) and `iterable<DOMString>`, so WebIDL §3.7.9 installs `%Symbol.iterator%` and
/// the four array iteration members over the class tokens in attribute order.
///
/// The indexed snapshot is taken once per `classList` access — `el.classList` is an
/// attribute getter, so every access re-reads the `class` attribute — and the `length`
/// accessor stays live, which is why `[...el.classList][0]` and `el.classList[0]` agree.
pub(crate) fn class_list_object(context: &mut Context, handle: u32) -> JsResult<JsValue> {
    let length = accessor_fn(context, class_length);
    let classes = classes_for_handle(handle, context);
    let mut init = ObjectInitializer::new(context);
    init.property(
        js_string!("__megi_node"),
        f64::from(handle),
        Attribute::all(),
    );
    for (index, class) in classes.iter().enumerate() {
        init.property(
            js_string!(index.to_string()),
            js_string!(class.as_str()),
            Attribute::all(),
        );
    }
    for (name, length, function) in [
        (
            "add",
            1usize,
            class_add as fn(&JsValue, &[JsValue], &mut Context) -> JsResult<JsValue>,
        ),
        ("remove", 1, class_remove),
        ("contains", 1, class_contains),
        ("toggle", 1, class_toggle),
        ("toString", 0, class_to_string),
        ("item", 1, class_item),
    ] {
        init.function(native(function), js_string!(name), length);
    }
    init.accessor(js_string!("length"), Some(length), None, Attribute::all());
    let list = init.build();
    define_iteration_methods(&list, IterationKind::Valued, context)?;
    Ok(JsValue::from(list))
}

/// Class tokens of the element behind `handle`, in attribute order (`""` when the element
/// is gone, which keeps `classList` reachable across detach/attach cycles).
fn classes_for_handle(handle: u32, context: &mut Context) -> Vec<String> {
    let Some(Ok(node_id)) = with_context_host(context, |host| host.node_for_handle(handle)) else {
        return Vec::new();
    };
    classes_of_node(node_id, context)
}

/// Reads the `class` attribute of `node_id` split on ASCII whitespace (DOM §3.2.4).
pub(crate) fn classes_of_node(node_id: NodeId, context: &mut Context) -> Vec<String> {
    with_context_host(context, |host| {
        host.document
            .try_node(node_id)
            .and_then(|node| {
                node.as_element()
                    .and_then(|element| element.get_attribute("class"))
            })
            .map(|value| value.split_ascii_whitespace().map(str::to_owned).collect())
            .unwrap_or_default()
    })
    .unwrap_or_default()
}

pub(crate) fn classes_of(this: &JsValue, context: &mut Context) -> JsResult<(NodeId, Vec<String>)> {
    let node_id = this_node(this, context)?;
    Ok((node_id, classes_of_node(node_id, context)))
}

pub(crate) fn write_classes(node_id: NodeId, classes: &[String], context: &mut Context) {
    with_context_host(context, |host| {
        if let Some(element) = host
            .document
            .try_node_mut(node_id)
            .and_then(|node| node.as_element_mut())
        {
            element.set_attribute(DomAttribute::new("class", classes.join(" ")), true);
        }
    });
}

/// WHATWG DOM §7.1 (`DOMTokenList`) «validate»:
///
/// > If *token* is the empty string, then throw a `SyntaxError` DOMException. If *token*
/// > contains any ASCII whitespace, then throw an `InvalidCharacterError` DOMException.
///
/// Both are `DOMException`s, not plain JS errors that only name the class in their message;
/// `add`, `remove`, `toggle` and `contains` share this step.
pub(crate) fn validate_class_token(token: &str, context: &mut Context) -> JsResult<()> {
    if token.is_empty() {
        return Err(sheet::dom_exception(
            context,
            "SyntaxError",
            "The token provided must not be empty.",
        ));
    }
    if token.chars().any(|ch| ch.is_ascii_whitespace()) {
        return Err(sheet::dom_exception(
            context,
            "InvalidCharacterError",
            "The token provided contains HTML space characters.",
        ));
    }
    Ok(())
}

pub(crate) fn class_add(
    this: &JsValue,
    args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    let (node_id, mut classes) = classes_of(this, context)?;
    let mut parsed = Vec::with_capacity(args.len());
    for index in 0..args.len() {
        let class = arg_string(args, index, context)?;
        validate_class_token(&class, context)?;
        parsed.push(class);
    }
    for class in parsed {
        if !classes.contains(&class) {
            classes.push(class);
        }
    }
    write_classes(node_id, &classes, context);
    Ok(JsValue::undefined())
}

pub(crate) fn class_remove(
    this: &JsValue,
    args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    let (node_id, mut classes) = classes_of(this, context)?;
    let mut parsed = Vec::with_capacity(args.len());
    for index in 0..args.len() {
        let class = arg_string(args, index, context)?;
        validate_class_token(&class, context)?;
        parsed.push(class);
    }
    for class in parsed {
        classes.retain(|existing| *existing != class);
    }
    write_classes(node_id, &classes, context);
    Ok(JsValue::undefined())
}

pub(crate) fn class_contains(
    this: &JsValue,
    args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    let (_, classes) = classes_of(this, context)?;
    let class = arg_string(args, 0, context)?;
    validate_class_token(&class, context)?;
    Ok(JsValue::from(classes.contains(&class)))
}

pub(crate) fn class_toggle(
    this: &JsValue,
    args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    let (node_id, mut classes) = classes_of(this, context)?;
    let class = arg_string(args, 0, context)?;
    validate_class_token(&class, context)?;
    let contains = classes.contains(&class);
    let add = match args.get(1) {
        Some(force) if !force.is_undefined() => force.to_boolean(),
        _ => !contains,
    };
    if add {
        if !contains {
            classes.push(class);
        }
    } else {
        classes.retain(|existing| *existing != class);
    }
    write_classes(node_id, &classes, context);
    Ok(JsValue::from(add))
}

pub(crate) fn class_to_string(
    this: &JsValue,
    _args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    let (_, classes) = classes_of(this, context)?;
    Ok(JsValue::from(js_string!(classes.join(" "))))
}

pub(crate) fn class_length(
    this: &JsValue,
    _args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    let (_, classes) = classes_of(this, context)?;
    Ok(JsValue::from(classes.len() as f64))
}
