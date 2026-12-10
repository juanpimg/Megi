//! Browser Web APIs for [`super::dom_runtime::DomRuntime`]: `localStorage`,
//! `sessionStorage`, `location`, `atob`/`btoa`, `document.write`/`writeln`,
//! `element.classList`, and `element.style`. Zero `boa_engine`, zero `unsafe`.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};

use megi_core::{Attribute, Document, Namespace, NodeId};

use super::dom_host_state::{install_accessor, node_from};
use super::heap::Heap;
use super::value::{ObjId, Value};

/// Camel-case CSS properties reflected onto the style object beyond the six
/// legacy accessors (ids 501..=512). Getter id = 800 + index, setter = 900 +
/// index; `handle_style` converts the name to kebab-case for the attribute.
const STYLE_PROPS: &[&str] = &[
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

#[derive(Default)]
pub(super) struct WebApiState {
    pub local_storage: HashMap<String, String>,
    pub session_storage: HashMap<String, String>,
    class_list_proto: Option<ObjId>,
    style_proto: Option<ObjId>,
}

/// Installs global `atob`/`btoa`, `localStorage`/`sessionStorage`, `location`,
/// `document.write`/`writeln`, and `classList`/`style` accessors on `__MegiNodeProto`.
pub(super) fn install_web_apis(
    heap: &mut Heap,
    global_obj: ObjId,
    node_proto: ObjId,
    url: &str,
) -> (WebApiState, ObjId) {
    for (name, id) in [("atob", 350_u16), ("btoa", 351)] {
        let k = heap.intern(name);
        heap.set_prop(global_obj, k, Value::NativeFunc(id));
    }
    install_storage(heap, global_obj, "localStorage", 352);
    install_storage(heap, global_obj, "sessionStorage", 357);
    install_location(heap, global_obj, url);

    let doc_obj = install_document_global(heap, global_obj, url);
    // HTML §7.3.3: `document.defaultView` is the realm's WindowProxy. Without
    // it, `ownerDocument.defaultView.getComputedStyle(...)` throws in scripts.
    let default_view = heap.intern("defaultView");
    heap.set_prop(doc_obj, default_view, Value::Obj(global_obj));
    for (name, id) in [("write", 362_u16), ("writeln", 363)] {
        let k = heap.intern(name);
        heap.set_prop(doc_obj, k, Value::NativeFunc(id));
    }

    install_accessor(heap, node_proto, "classList", Some(364), None);
    install_accessor(heap, node_proto, "style", Some(365), None);

    let cl_proto = install_proto_obj(
        heap,
        global_obj,
        "__MegiClassListProto",
        &[
            ("add", 366),
            ("remove", 367),
            ("contains", 368),
            ("toggle", 369),
        ],
        Some(("length", 370, None)),
    );
    let st_proto = install_proto_obj(
        heap,
        global_obj,
        "__MegiStyleProto",
        &[
            ("getPropertyValue", 371),
            ("setProperty", 372),
            ("removeProperty", 373),
        ],
        Some(("cssText", 374, Some(375))),
    );
    for (name, get_id, set_id) in [
        ("backgroundColor", 501, 502),
        ("color", 503, 504),
        ("width", 505, 506),
        ("height", 507, 508),
        ("display", 509, 510),
        ("opacity", 511, 512),
    ] {
        install_accessor(heap, st_proto, name, Some(get_id), Some(set_id));
    }
    // Wider camelCase surface (CSSOM §6.5.1): scripts such as GSAP write
    // `style.marginTop`, `style.transform`, ... Getter ids are 800+index,
    // setter ids 900+index into STYLE_PROPS; handle_style maps them back.
    install_accessor(heap, st_proto, "length", Some(613), None);
    for (idx, name) in STYLE_PROPS.iter().enumerate() {
        install_accessor(
            heap,
            st_proto,
            name,
            Some(800 + idx as u16),
            Some(900 + idx as u16),
        );
    }
    (
        WebApiState {
            local_storage: HashMap::new(),
            session_storage: HashMap::new(),
            class_list_proto: Some(cl_proto),
            style_proto: Some(st_proto),
        },
        doc_obj,
    )
}

fn install_proto_obj(
    heap: &mut Heap,
    global_obj: ObjId,
    global_name: &str,
    methods: &[(&str, u16)],
    acc: Option<(&str, u16, Option<u16>)>,
) -> ObjId {
    let proto = heap.alloc_object(None);
    let gk = heap.intern(global_name);
    heap.set_prop(global_obj, gk, Value::Obj(proto));
    for &(name, id) in methods {
        let k = heap.intern(name);
        heap.set_prop(proto, k, Value::NativeFunc(id));
    }
    if let Some((name, get_id, set_id)) = acc {
        install_accessor(heap, proto, name, Some(get_id), set_id);
    }
    proto
}

fn install_storage(heap: &mut Heap, global_obj: ObjId, name: &str, base: u16) {
    let obj = heap.alloc_object(None);
    for (offset, method) in ["getItem", "setItem", "removeItem", "clear"]
        .into_iter()
        .enumerate()
    {
        let k = heap.intern(method);
        heap.set_prop(obj, k, Value::NativeFunc(base + offset as u16));
    }
    install_accessor(heap, obj, "length", Some(base + 4), None);
    let k = heap.intern(name);
    heap.set_prop(global_obj, k, Value::Obj(obj));
}

fn install_location(heap: &mut Heap, global_obj: ObjId, url: &str) {
    let loc = heap.alloc_object(None);
    let (protocol, after_scheme) = url
        .split_once("://")
        .map_or(("", url), |(p, rest)| (p, rest));
    let proto_str = if protocol.is_empty() {
        String::new()
    } else {
        format!("{protocol}:")
    };
    let (host, rest) = after_scheme
        .split_once('/')
        .map_or((after_scheme, ""), |(h, r)| (h, r));
    let path_full = if protocol.is_empty() {
        url.to_owned()
    } else {
        format!("/{rest}")
    };
    let (path_no_hash, hash) = path_full
        .split_once('#')
        .map_or((path_full.as_str(), String::new()), |(a, b)| {
            (a, format!("#{b}"))
        });
    let (pathname, search) = path_no_hash
        .split_once('?')
        .map_or((path_no_hash, String::new()), |(a, b)| (a, format!("?{b}")));
    let origin = if protocol.is_empty() || host.is_empty() {
        "null".to_owned()
    } else {
        format!("{protocol}://{host}")
    };
    for (k, v) in [
        ("href", url),
        ("protocol", &proto_str),
        ("host", host),
        ("hostname", host.split(':').next().unwrap_or(host)),
        ("pathname", pathname),
        ("search", &search),
        ("hash", &hash),
        ("origin", &origin),
    ] {
        let key = heap.intern(k);
        let val = heap.intern(v);
        heap.set_prop(loc, key, Value::Str(val));
    }
    let k = heap.intern("location");
    heap.set_prop(global_obj, k, Value::Obj(loc));
}

/// Dispatches Web API ids `350..=375`.
pub(super) fn handle_web_api(
    id: u16,
    this_val: Value,
    args: &[Value],
    state: &mut WebApiState,
    doc: &Arc<Mutex<Document>>,
    heap: &mut Heap,
) -> Value {
    match id {
        350 => {
            let input = args.first().map_or_else(String::new, |v| v.format(heap));
            b64_decode(&input).map_or(Value::Undefined, |s| Value::Str(heap.intern(&s)))
        }
        351 => {
            let input = args.first().map_or_else(String::new, |v| v.format(heap));
            let encoded = b64_encode(input.as_bytes());
            Value::Str(heap.intern(&encoded))
        }
        352..=356 => handle_storage(id - 352, args, &mut state.local_storage, heap),
        357..=361 => handle_storage(id - 357, args, &mut state.session_storage, heap),
        362 | 363 => {
            let mut html = args
                .iter()
                .map(|v| v.format(heap))
                .collect::<Vec<_>>()
                .join("");
            if id == 363 {
                html.push('\n');
            }
            let mut guard = doc.lock().unwrap_or_else(PoisonError::into_inner);
            if let Some(body) = guard.body() {
                let tmp = guard.create_element(Namespace::Html, "div", Vec::new());
                let _ = megi_html::set_inner_html(&mut guard, tmp, &html);
                let new_nodes: Vec<NodeId> = guard.children_ids(tmp).collect();
                for cid in new_nodes {
                    guard.append_child(body, cid);
                }
            }
            Value::Undefined
        }
        364 | 365 => {
            let Some(nid) = node_from(this_val, heap) else {
                return Value::Undefined;
            };
            let proto = if id == 364 {
                state.class_list_proto
            } else {
                state.style_proto
            };
            let obj = heap.alloc_object(proto);
            let k = heap.intern("__node");
            heap.set_prop(obj, k, Value::from_f64(f64::from(nid.get())));
            Value::Obj(obj)
        }
        366..=370 => handle_class_list(id, this_val, args, doc, heap),
        371..=375 | 501..=512 | 613 | 800..=859 | 900..=959 => {
            handle_style(id, this_val, args, doc, heap)
        }
        _ => Value::Undefined,
    }
}

fn handle_storage(
    op: u16,
    args: &[Value],
    map: &mut HashMap<String, String>,
    heap: &mut Heap,
) -> Value {
    match op {
        0 => {
            let k = args.first().map_or_else(String::new, |v| v.format(heap));
            map.get(&k)
                .map_or(Value::Null, |v| Value::Str(heap.intern(v)))
        }
        1 => {
            let k = args.first().map_or_else(String::new, |v| v.format(heap));
            let v = args.get(1).map_or_else(String::new, |v| v.format(heap));
            map.insert(k, v);
            Value::Undefined
        }
        2 => {
            let k = args.first().map_or_else(String::new, |v| v.format(heap));
            map.remove(&k);
            Value::Undefined
        }
        3 => {
            map.clear();
            Value::Undefined
        }
        4 => Value::Int(map.len() as i32),
        _ => Value::Undefined,
    }
}

fn handle_class_list(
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
    let mut classes: Vec<String> = guard
        .try_node(nid)
        .and_then(|n| n.as_element())
        .and_then(|e| e.get_attribute("class"))
        .map_or_else(Vec::new, |s| {
            s.split_whitespace().map(str::to_owned).collect()
        });
    let arg_names: Vec<String> = args.iter().map(|v| v.format(heap)).collect();
    match id {
        366 => {
            for c in arg_names {
                if !c.is_empty() && !classes.contains(&c) {
                    classes.push(c);
                }
            }
            set_attr(&mut guard, nid, "class", &classes.join(" "));
            Value::Undefined
        }
        367 => {
            classes.retain(|c| !arg_names.contains(c));
            set_attr(&mut guard, nid, "class", &classes.join(" "));
            Value::Undefined
        }
        368 => Value::Bool(
            arg_names
                .first()
                .is_some_and(|c| classes.iter().any(|x| x == c)),
        ),
        369 => {
            let Some(name) = arg_names.first() else {
                return Value::Bool(false);
            };
            let present = if let Some(pos) = classes.iter().position(|x| x == name) {
                classes.remove(pos);
                false
            } else {
                classes.push(name.clone());
                true
            };
            set_attr(&mut guard, nid, "class", &classes.join(" "));
            Value::Bool(present)
        }
        370 => Value::Int(classes.len() as i32),
        _ => Value::Undefined,
    }
}

/// Serializes declarations the CSSOM way: `name: value;` per declaration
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

fn handle_style(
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
        800..=859 => {
            let property = style_prop_kebab(STYLE_PROPS[(id - 800) as usize]);
            let found = decls
                .iter()
                .rev()
                .find(|(key, _)| key == &property)
                .map_or("", |(_, value)| value.as_str());
            Value::Str(heap.intern(found))
        }
        900..=959 => {
            let property = style_prop_kebab(STYLE_PROPS[(id - 900) as usize]);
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

fn set_attr(doc: &mut Document, nid: NodeId, name: &str, value: &str) {
    if let Some(el) = doc.try_node_mut(nid).and_then(|n| n.as_element_mut()) {
        el.set_attribute(Attribute::new(name, value), true);
    }
}

fn b64_encode(input: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
    for chunk in input.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = chunk.get(1).copied().unwrap_or(0) as u32;
        let b2 = chunk.get(2).copied().unwrap_or(0) as u32;
        let n = (b0 << 16) | (b1 << 8) | b2;
        out.push(TABLE[((n >> 18) & 63) as usize] as char);
        out.push(TABLE[((n >> 12) & 63) as usize] as char);
        out.push(if chunk.len() > 1 {
            TABLE[((n >> 6) & 63) as usize] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            TABLE[(n & 63) as usize] as char
        } else {
            '='
        });
    }
    out
}

fn b64_decode(input: &str) -> Option<String> {
    let bytes: Vec<u8> = input.bytes().filter(|b| !b.is_ascii_whitespace()).collect();
    if !bytes.len().is_multiple_of(4) {
        return None;
    }
    let val = |b: u8| -> Option<u32> {
        Some(match b {
            b'A'..=b'Z' => u32::from(b - b'A'),
            b'a'..=b'z' => u32::from(b - b'a' + 26),
            b'0'..=b'9' => u32::from(b - b'0' + 52),
            b'+' => 62,
            b'/' => 63,
            _ => return None,
        })
    };
    let mut out = Vec::with_capacity(bytes.len() * 3 / 4);
    for chunk in bytes.as_chunks::<4>().0 {
        let n = (val(chunk[0])? << 18)
            | (val(chunk[1])? << 12)
            | (if chunk[2] == b'=' { 0 } else { val(chunk[2])? } << 6)
            | (if chunk[3] == b'=' { 0 } else { val(chunk[3])? });
        out.push((n >> 16) as u8);
        if chunk[2] != b'=' {
            out.push(((n >> 8) & 0xFF) as u8);
        }
        if chunk[3] != b'=' {
            out.push((n & 0xFF) as u8);
        }
    }
    Some(out.into_iter().map(char::from).collect())
}

fn install_document_global(heap: &mut Heap, global_obj: ObjId, url: &str) -> ObjId {
    let doc = heap.alloc_object(None);
    for (name, get_id, set_id) in [
        ("body", Some(300_u16), None),
        ("head", Some(301), None),
        ("documentElement", Some(302), None),
        ("title", Some(303), Some(304)),
    ] {
        install_accessor(heap, doc, name, get_id, set_id);
    }
    for (name, id) in [
        ("getElementById", 305_u16),
        ("getElementsByTagName", 306),
        ("getElementsByClassName", 307),
        ("querySelector", 308),
        ("querySelectorAll", 309),
        ("createElement", 310),
        ("createTextNode", 311),
        ("createComment", 462),
        ("createDocumentFragment", 463),
        // WHATWG DOM §2.9: document is an EventTarget like window and nodes.
        ("addEventListener", 332),
        ("dispatchEvent", 333),
    ] {
        let key = heap.intern(name);
        heap.set_prop(doc, key, Value::NativeFunc(id));
    }
    let url_key = heap.intern("URL");
    let url_val = heap.intern(url);
    heap.set_prop(doc, url_key, Value::Str(url_val));
    let doc_key = heap.intern("document");
    heap.set_prop(global_obj, doc_key, Value::Obj(doc));
    // HTML §7.1.1 / ECMA-262 §18.1: both names alias the global object.
    for name in ["window", "globalThis"] {
        let key = heap.intern(name);
        heap.set_prop(global_obj, key, Value::Obj(global_obj));
    }
    doc
}
