//! `CSSStyleDeclaration` reflection for `element.style` (CSSOM §6):
//! get/set/removeProperty plus the camelCase accessor surface serialized
//! back into the `style` content attribute. Split from `dom_web_apis`.

use std::sync::{Arc, Mutex, PoisonError};

use megi_core::{Attribute, Document, NodeId};

use super::dom_host_state::node_from;
use super::heap::Heap;
use super::value::Value;

/// Camel-case CSS properties reflected onto the style object beyond the six
/// legacy accessors (ids 501..=512). Getter id = 800 + index, setter =
/// 1000 + index (960..=989 is the interface-constructor range, so setters
/// cannot live at 900 + index for a 62-entry table); `handle_style`
/// converts the name to kebab-case for the attribute.
pub(super) const STYLE_GET_BASE: u16 = 800;
pub(super) const STYLE_SET_BASE: u16 = 1000;
pub(super) const STYLE_PROPS: &[&str] = &[
    "marginTop",
    "marginRight",
    "marginBottom",
    "marginLeft",
    "paddingTop",
    "paddingRight",
    "paddingBottom",
    "paddingLeft",
    "fontSize",
    "fontWeight",
    "fontStyle",
    "fontFamily",
    "lineHeight",
    "letterSpacing",
    "textAlign",
    "textDecoration",
    "textTransform",
    "verticalAlign",
    "position",
    "top",
    "right",
    "bottom",
    "left",
    "visibility",
    "zIndex",
    "overflow",
    "overflowX",
    "overflowY",
    "float",
    "clear",
    "cursor",
    "pointerEvents",
    "userSelect",
    "whiteSpace",
    "wordBreak",
    "boxSizing",
    "maxWidth",
    "maxHeight",
    "minWidth",
    "minHeight",
    "background",
    "backgroundImage",
    "border",
    "borderRadius",
    "borderWidth",
    "borderColor",
    "boxShadow",
    "transform",
    "transition",
    "animation",
    "flex",
    "flexDirection",
    "flexWrap",
    "justifyContent",
    "alignItems",
    "alignContent",
    "alignSelf",
    "gap",
    "gridTemplateColumns",
    "gridTemplateRows",
    "objectFit",
    "outline",
];

// Getter range 800..=861 and setter range 1000..=1061 must cover the table.
const _: () = assert!(STYLE_PROPS.len() <= 62);

fn style_prop_kebab(camel: &str) -> String {
    let mut out = String::with_capacity(camel.len() + 4);
    for ch in camel.chars() {
        if ch.is_ascii_uppercase() {
            out.push('-');
            out.push(ch.to_ascii_lowercase());
        } else {
            out.push(ch);
        }
    }
    out
}

/// (trailing semicolon included), which is what getAttribute('style') shows.
fn serialize_decls(decls: &[(String, String)]) -> String {
    if decls.is_empty() {
        return String::new();
    }
    let mut css = decls
        .iter()
        .map(|(k, v)| format!("{k}: {v}"))
        .collect::<Vec<_>>()
        .join("; ");
    css.push(';');
    css
}

pub(super) fn handle_style(
    id: u16,
    this_val: Value,
    args: &[Value],
    doc: &Arc<Mutex<Document>>,
    heap: &mut Heap,
) -> Value {
    let Some(nid) = node_from(this_val, heap) else {
        return Value::Undefined;
    };
    let mut guard = doc.lock().unwrap_or_else(PoisonError::into_inner);
    let raw = guard
        .try_node(nid)
        .and_then(|n| n.as_element())
        .and_then(|e| e.get_attribute("style"))
        .unwrap_or("")
        .to_owned();
    let mut decls: Vec<(String, String)> = raw
        .split(';')
        .filter_map(|p| {
            let (k, v) = p.split_once(':')?;
            let (k, v) = (k.trim().to_ascii_lowercase(), v.trim().to_owned());
            (!k.is_empty()).then_some((k, v))
        })
        .collect();
    match id {
        613 => Value::Int(decls.len() as i32),
        800..=861 => {
            let property = style_prop_kebab(STYLE_PROPS[(id - 800) as usize]);
            let found = decls
                .iter()
                .rev()
                .find(|(key, _)| key == &property)
                .map_or("", |(_, value)| value.as_str());
            Value::Str(heap.intern(found))
        }
        1000..=1061 => {
            let property = style_prop_kebab(STYLE_PROPS[(id - STYLE_SET_BASE) as usize]);
            let value = args.first().map_or_else(String::new, |v| v.format(heap));
            decls.retain(|(key, _)| key != &property);
            if !value.is_empty() {
                decls.push((property, value));
            }
            let css = serialize_decls(&decls);
            set_attr(&mut guard, nid, "style", &css);
            Value::Undefined
        }
        501 | 503 | 505 | 507 | 509 | 511 => {
            let property = match id {
                501 => "background-color",
                503 => "color",
                505 => "width",
                507 => "height",
                509 => "display",
                _ => "opacity",
            };
            let found = decls
                .iter()
                .rev()
                .find(|(key, _)| key == property)
                .map_or("", |(_, value)| value.as_str());
            Value::Str(heap.intern(found))
        }
        502 | 504 | 506 | 508 | 510 | 512 => {
            let property = match id {
                502 => "background-color",
                504 => "color",
                506 => "width",
                508 => "height",
                510 => "display",
                _ => "opacity",
            };
            let value = args.first().map_or_else(String::new, |v| v.format(heap));
            decls.retain(|(key, _)| key != property);
            if !value.is_empty() {
                decls.push((property.to_owned(), value));
            }
            let css = serialize_decls(&decls);
            set_attr(&mut guard, nid, "style", &css);
            Value::Undefined
        }
        371 => {
            let prop = args
                .first()
                .map_or_else(String::new, |v| v.format(heap).to_ascii_lowercase());
            let found = decls
                .iter()
                .rev()
                .find(|(k, _)| k == &prop)
                .map_or("", |(_, v)| v.as_str());
            Value::Str(heap.intern(found))
        }
        372 => {
            let prop = args
                .first()
                .map_or_else(String::new, |v| v.format(heap).to_ascii_lowercase());
            let val = args.get(1).map_or_else(String::new, |v| v.format(heap));
            decls.retain(|(k, _)| k != &prop);
            if !val.is_empty() {
                decls.push((prop, val));
            }
            let css = serialize_decls(&decls);
            set_attr(&mut guard, nid, "style", &css);
            Value::Undefined
        }
        373 => {
            let prop = args
                .first()
                .map_or_else(String::new, |v| v.format(heap).to_ascii_lowercase());
            let old = decls
                .iter()
                .rev()
                .find(|(k, _)| k == &prop)
                .map_or_else(String::new, |(_, v)| v.clone());
            decls.retain(|(k, _)| k != &prop);
            let css = serialize_decls(&decls);
            set_attr(&mut guard, nid, "style", &css);
            Value::Str(heap.intern(&old))
        }
        374 => Value::Str(heap.intern(&raw)),
        375 => {
            let css = args.first().map_or_else(String::new, |v| v.format(heap));
            set_attr(&mut guard, nid, "style", &css);
            Value::Undefined
        }
        _ => Value::Undefined,
    }
}

pub(super) fn set_attr(doc: &mut Document, nid: NodeId, name: &str, value: &str) {
    if let Some(el) = doc.try_node_mut(nid).and_then(|n| n.as_element_mut()) {
        el.set_attribute(Attribute::new(name, value), true);
    }
}
