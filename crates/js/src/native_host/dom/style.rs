//! Inline `CSSStyleDeclaration` callbacks (CSSOM §2.2).
//!
//! Each element wrapper gets one pre-created style object; property getters and
//! a shared setter read/write the `style` content attribute through the arena,
//! so `style.display = "none"` and `getAttribute("style")` never disagree.

use megi_core::{Attribute, Document, NodeId};
use megi_js_native::{Interpreter, JsError, Value};

use super::{handle, text};
use crate::native_host::RealmState;

/// Style property getters (`STYLE_GET_BASE + index` into [`STYLE_PROPERTIES`]).
const STYLE_GET_BASE: u32 = 2_000;
/// One setter id for every style property: setters receive the property name.
const STYLE_SET: u32 = 3_000;
const STYLE_CSS_TEXT_GET: u32 = 3_001;
const STYLE_CSS_TEXT_SET: u32 = 3_002;
pub(crate) const STYLE_SET_PROPERTY: u32 = 3_003;
pub(crate) const STYLE_GET_PROPERTY: u32 = 3_004;

/// Inline-style properties exposed as accessors (CSSOM §2.2), camelCase.
const STYLE_PROPERTIES: &[&str] = &[
    "display",
    "visibility",
    "color",
    "backgroundColor",
    "width",
    "height",
    "position",
    "top",
    "left",
    "opacity",
];

/// One pre-created `CSSStyleDeclaration` object for an element wrapper.
pub(crate) struct StyleSlot {
    pub(crate) object: u32,
    pub(crate) element: Option<u32>,
}

/// Installs the inline-style accessors of one `CSSStyleDeclaration` object.
pub(crate) fn install_accessors(interpreter: &mut Interpreter, object: u32) -> Result<(), JsError> {
    for (index, name) in STYLE_PROPERTIES.iter().enumerate() {
        interpreter.define_getter(object, name, STYLE_GET_BASE + index as u32)?;
        interpreter.define_setter(object, name, STYLE_SET)?;
    }
    interpreter.define_getter(object, "cssText", STYLE_CSS_TEXT_GET)?;
    interpreter.define_setter(object, "cssText", STYLE_CSS_TEXT_SET)?;
    Ok(())
}

/// Returns (assigning one on first access) the style object for an element.
pub(super) fn style_for(state: &mut RealmState, this: &Value) -> Option<Value> {
    let wrapper = handle(this)?;
    let node = state.node_of_object(wrapper)?;
    if let Some((_, object)) = state.style_cache.iter().find(|(cached, _)| *cached == node) {
        return Some(Value::Object(*object));
    }
    if state.document.try_node(node)?.as_element().is_none() {
        return Some(Value::Null);
    }
    let position = state
        .styles
        .iter()
        .position(|slot| slot.element.is_none())?;
    let slot = &mut state.styles[position];
    slot.element = Some(wrapper);
    let object = slot.object;
    state.style_cache.push((node, object));
    Some(Value::Object(object))
}

/// Arena node behind a style object (via the element wrapper it was handed to).
fn style_node(state: &RealmState, style: u32) -> Option<NodeId> {
    let slot = state.styles.iter().find(|slot| slot.object == style)?;
    state.node_of_object(slot.element?)
}

/// CSS property name for a camelCase JS property (`backgroundColor` -> `background-color`).
fn css_name(property: &str) -> String {
    let mut name = String::with_capacity(property.len() + 4);
    for character in property.chars() {
        if character.is_ascii_uppercase() {
            name.push('-');
            name.push(character.to_ascii_lowercase());
        } else {
            name.push(character);
        }
    }
    name
}

fn style_read(document: &Document, node: NodeId, property: &str) -> String {
    let Some(style) = document
        .try_node(node)
        .and_then(|node| node.as_element())
        .and_then(|element| element.get_attribute("style"))
    else {
        return String::new();
    };
    let property = css_name(property);
    megi_css::parse_inline_declarations(style)
        .into_iter()
        .find(|declaration| declaration.name == property)
        .map(|declaration| declaration.raw_value)
        .unwrap_or_default()
}

fn style_write(document: &mut Document, node: NodeId, property: &str, value: &str) {
    let property = css_name(property);
    let mut declarations: Vec<(String, String)> = document
        .try_node(node)
        .and_then(|node| node.as_element())
        .and_then(|element| element.get_attribute("style"))
        .map(|style| {
            megi_css::parse_inline_declarations(style)
                .into_iter()
                .map(|declaration| (declaration.name, declaration.raw_value))
                .collect()
        })
        .unwrap_or_default();
    declarations.retain(|(name, _)| *name != property || !value.is_empty());
    if let Some(declaration) = declarations.iter_mut().find(|(name, _)| *name == property) {
        declaration.1 = value.to_owned();
    } else if !value.is_empty() {
        declarations.push((property, value.to_owned()));
    }
    let text = declarations
        .iter()
        .map(|(name, value)| format!("{name}: {value};"))
        .collect::<Vec<_>>()
        .join(" ");
    let Some(element) = document
        .try_node_mut(node)
        .and_then(|node| node.as_element_mut())
    else {
        return;
    };
    if text.is_empty() {
        element.remove_attribute("style");
    } else {
        element.set_attribute(Attribute::new("style", text), true);
    }
}

/// Dispatches the inline-style callbacks; `None` means "not a style id".
pub(super) fn call(state: &mut RealmState, id: u32, this: &Value, args: &[Value]) -> Option<Value> {
    if (STYLE_GET_BASE..STYLE_GET_BASE + STYLE_PROPERTIES.len() as u32).contains(&id) {
        let property = STYLE_PROPERTIES[(id - STYLE_GET_BASE) as usize];
        let node = style_node(state, handle(this)?)?;
        return Some(Value::String(style_read(&state.document, node, property)));
    }
    match id {
        STYLE_SET => {
            let property = text(args.first());
            let value = text(args.get(1));
            let node = style_node(state, handle(this)?)?;
            style_write(&mut state.document, node, &property, &value);
            Some(Value::Undefined)
        }
        STYLE_CSS_TEXT_GET => {
            let node = style_node(state, handle(this)?)?;
            let text = state
                .document
                .try_node(node)
                .and_then(|node| node.as_element())
                .and_then(|element| element.get_attribute("style"))
                .unwrap_or_default();
            Some(Value::String(text.to_owned()))
        }
        STYLE_CSS_TEXT_SET => {
            let node = style_node(state, handle(this)?)?;
            let text = text(args.get(1));
            let element = state.document.try_node_mut(node)?.as_element_mut()?;
            if text.is_empty() {
                element.remove_attribute("style");
            } else {
                element.set_attribute(Attribute::new("style", text), true);
            }
            Some(Value::Undefined)
        }
        STYLE_SET_PROPERTY => {
            let style = handle(args.first()?)?;
            let property = text(args.get(1));
            let value = text(args.get(2));
            let node = style_node(state, style)?;
            style_write(&mut state.document, node, &property, &value);
            Some(Value::Undefined)
        }
        STYLE_GET_PROPERTY => {
            let style = handle(args.first()?)?;
            let property = text(args.get(1));
            let node = style_node(state, style)?;
            Some(Value::String(style_read(&state.document, node, &property)))
        }
        _ => None,
    }
}
