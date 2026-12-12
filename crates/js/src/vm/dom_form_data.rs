//! `FormData` construction and multipart serialization for `DomRuntime`.
//! Split from `dom_net_canvas` for the per-file size cap.

use std::sync::{Arc, Mutex, PoisonError};

use megi_core::Document;

use super::dom_host_state::{node_from, prop_by_name};
use super::heap::Heap;
use super::value::{ObjId, Value};

/// Reads a FormData object's entries as (name, value) string pairs.
fn form_data_entries(obj: ObjId, heap: &Heap) -> Vec<(String, String)> {
    let Some(Value::Obj(entries)) = prop_by_name(obj, "__entries", heap) else {
        return Vec::new();
    };
    let Some(rows) = heap.array_elements(entries) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for row in rows {
        if let Value::Obj(row_obj) = row
            && let Some(parts) = heap.array_elements(*row_obj)
            && parts.len() >= 2
        {
            out.push((parts[0].format(heap), parts[1].format(heap)));
        }
    }
    out
}

fn store_form_data_entries(obj: ObjId, heap: &mut Heap, entries: &[(String, String)]) {
    let mut rows = Vec::with_capacity(entries.len());
    for (name, value) in entries {
        let name_id = heap.intern(name);
        let value_id = heap.intern(value);
        let row = heap.alloc_array(vec![Value::Str(name_id), Value::Str(value_id)]);
        rows.push(Value::Obj(row));
    }
    let array = heap.alloc_array(rows);
    let key = heap.intern("__entries");
    heap.set_prop(obj, key, Value::Obj(array));
}

/// Serializes entries as multipart/form-data with the historical boundary.
#[cfg_attr(not(feature = "native-vm"), allow(dead_code))]
pub(super) fn serialize_form_data(obj: ObjId, heap: &Heap) -> Vec<u8> {
    const BOUNDARY: &str = "----megiformboundary";
    let mut out = String::new();
    for (name, value) in form_data_entries(obj, heap) {
        out.push_str(&format!(
            "--{BOUNDARY}\r\nContent-Disposition: form-data; name=\"{name}\"\r\n\r\n{value}\r\n"
        ));
    }
    out.push_str(&format!("--{BOUNDARY}--\r\n"));
    out.into_bytes()
}

pub(super) fn create_form_data(
    args: &[Value],
    doc: &Arc<Mutex<Document>>,
    heap: &mut Heap,
) -> Value {
    let obj = heap.alloc_object(None);
    let marker = heap.intern("__megiFormData");
    heap.set_prop(obj, marker, Value::Bool(true));
    for (name, id) in [
        ("append", 627_u16),
        ("set", 628),
        ("get", 629),
        ("getAll", 630),
        ("has", 631),
        ("delete", 632),
    ] {
        let key = heap.intern(name);
        heap.set_prop(obj, key, Value::NativeFunc(id));
    }
    let mut entries: Vec<(String, String)> = Vec::new();
    if let Some(form) = args.first().and_then(|v| node_from(*v, heap)) {
        // FormData(form) (HTML §4.10.21.3): successful controls in tree order.
        let guard = doc.lock().unwrap_or_else(PoisonError::into_inner);
        for nid in guard.descendants(form) {
            let Some(el) = guard.try_node(nid).and_then(|n| n.as_element()) else {
                continue;
            };
            let tag = el.local_name.to_ascii_lowercase();
            if !matches!(tag.as_str(), "input" | "textarea" | "select") {
                continue;
            }
            let Some(name) = el.get_attribute("name").filter(|n| !n.is_empty()) else {
                continue;
            };
            let name = name.to_owned();
            if el.get_attribute("disabled").is_some() {
                continue;
            }
            let value = match tag.as_str() {
                "textarea" => guard.text_content(nid),
                "select" => {
                    let mut chosen = String::new();
                    for child in guard.descendants(nid) {
                        let Some(opt) = guard.try_node(child).and_then(|n| n.as_element()) else {
                            continue;
                        };
                        if !opt.local_name.eq_ignore_ascii_case("option") {
                            continue;
                        }
                        if chosen.is_empty() || opt.get_attribute("selected").is_some() {
                            chosen = opt
                                .get_attribute("value")
                                .unwrap_or_else(|| guard.text_content(child));
                        }
                        if opt.get_attribute("selected").is_some() {
                            break;
                        }
                    }
                    chosen
                }
                _ => {
                    let ty = el
                        .get_attribute("type")
                        .unwrap_or_else(|| "text".to_owned())
                        .to_ascii_lowercase();
                    match ty.as_str() {
                        "submit" | "button" | "reset" | "file" | "image" => continue,
                        "checkbox" | "radio" => {
                            if el.get_attribute("checked").is_none() {
                                continue;
                            }
                            el.get_attribute("value").unwrap_or_else(|| "on".to_owned())
                        }
                        _ => el.get_attribute("value").unwrap_or_default(),
                    }
                }
            };
            entries.push((name, value));
        }
    }
    store_form_data_entries(obj, heap, &entries);
    Value::Obj(obj)
}

pub(super) fn handle_form_data_method(
    id: u16,
    this_val: Value,
    args: &[Value],
    heap: &mut Heap,
) -> Value {
    let Value::Obj(obj) = this_val else {
        return Value::Undefined;
    };
    let name = args.first().map_or_else(String::new, |v| v.format(heap));
    let mut entries = form_data_entries(obj, heap);
    match id {
        627 => {
            let value = args.get(1).map_or_else(String::new, |v| v.format(heap));
            entries.push((name, value));
            store_form_data_entries(obj, heap, &entries);
            Value::Undefined
        }
        628 => {
            let value = args.get(1).map_or_else(String::new, |v| v.format(heap));
            let replaced_entries: Vec<(String, String)> = {
                let mut out = Vec::with_capacity(entries.len());
                let mut replaced = false;
                for (n, v) in entries {
                    if n == name {
                        if !replaced {
                            out.push((n, value.clone()));
                            replaced = true;
                        }
                    } else {
                        out.push((n, v));
                    }
                }
                if !replaced {
                    out.push((name.clone(), value));
                }
                out
            };
            entries = replaced_entries;
            store_form_data_entries(obj, heap, &entries);
            Value::Undefined
        }
        629 => entries
            .iter()
            .find(|(n, _)| *n == name)
            .map_or(Value::Null, |(_, v)| {
                let id = heap.intern(v);
                Value::Str(id)
            }),
        630 => {
            let values: Vec<Value> = entries
                .iter()
                .filter(|(n, _)| *n == name)
                .map(|(_, v)| {
                    let id = heap.intern(v);
                    Value::Str(id)
                })
                .collect();
            Value::Obj(heap.alloc_array(values))
        }
        631 => Value::Bool(entries.iter().any(|(n, _)| *n == name)),
        _ => {
            entries.retain(|(n, _)| *n != name);
            store_form_data_entries(obj, heap, &entries);
            Value::Undefined
        }
    }
}
