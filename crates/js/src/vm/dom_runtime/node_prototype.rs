//! Node prototype installation for `DomRuntime` (split out of
//! `dom_runtime.rs` for the 500-line file cap, AGENTS.md §4).

use super::super::dom_host_state::install_accessor;
use super::super::heap::Heap;
use super::super::value::{ObjId, Value};

pub(super) fn install_node_prototype(heap: &mut Heap, global_obj: ObjId) -> ObjId {
    let proto = heap.alloc_object(None);
    let proto_key = heap.intern("__MegiNodeProto");
    heap.set_prop(global_obj, proto_key, Value::Obj(proto));
    for (k, gid, sid) in [
        ("value", Some(471_u16), Some(472)),
        ("textContent", Some(312_u16), Some(313_u16)),
        ("isConnected", Some(633_u16), None),
        ("returnValue", Some(731_u16), None),
        ("contentDocument", Some(646_u16), None),
        ("contentWindow", Some(647_u16), None),
        ("innerHTML", Some(314), Some(315)),
        ("outerHTML", Some(316), None),
        ("id", Some(317), Some(318)),
        ("className", Some(319), Some(320)),
        ("classList", Some(446), None),
        ("src", Some(334), Some(335)),
        ("type", Some(336), Some(337)),
        ("tagName", Some(321), None),
        ("nodeName", Some(321), None),
        ("nodeType", Some(376), None),
        ("children", Some(322), None),
        ("parentNode", Some(323), None),
        ("firstChild", Some(324), None),
        ("nextSibling", Some(325), None),
        ("previousSibling", Some(377), None),
        ("lastChild", Some(378), None),
        ("parentElement", Some(379), None),
        ("childNodes", Some(459), None),
        ("nextElementSibling", Some(460), None),
        ("previousElementSibling", Some(461), None),
    ] {
        install_accessor(heap, proto, k, gid, sid);
    }
    for (k, id) in [
        ("getAttribute", 326_u16),
        ("setAttribute", 327),
        ("removeAttribute", 328),
        ("hasAttribute", 329),
        ("appendChild", 330),
        ("removeChild", 331),
        ("addEventListener", 332),
        ("dispatchEvent", 333),
        ("removeEventListener", 334),
        ("insertBefore", 338),
        ("replaceChild", 339),
        ("cloneNode", 340),
        ("contains", 341),
        ("hasChildNodes", 342),
        ("remove", 343),
        ("getRootNode", 344),
        ("matches", 345),
        ("closest", 346),
        ("querySelector", 347),
        ("querySelectorAll", 348),
        ("getElementsByTagName", 349),
        ("getElementsByClassName", 464),
        ("assign", 458),
        ("show", 728),
        ("showModal", 729),
        ("close", 730),
        ("insertAdjacentHTML", 602),
        ("prepend", 603),
        ("append", 604),
        ("before", 605),
        ("after", 606),
    ] {
        let key = heap.intern(k);
        heap.set_prop(proto, key, Value::NativeFunc(id));
    }
    proto
}
