//! Selector querying and GC-root collection for host state (split from
//! `dom_host_state` for the per-file size cap).

use megi_core::{Document, NodeId};

use super::dom_host_state::NativeHostState;
use super::value::Value;

pub(super) fn query_selector(doc: &Document, selector: &str) -> Vec<NodeId> {
    // Full selector engine (compounds, combinators, pseudo-classes) when the
    // megi-css dependency is available; the simple tag/class/id fallback
    // covers builds without it.
    #[cfg(feature = "native-vm")]
    {
        megi_css::query::query_selector_all(doc, selector)
    }
    #[cfg(not(feature = "native-vm"))]
    {
        if let Some(id) = selector.strip_prefix('#') {
            doc.get_element_by_id(id).into_iter().collect()
        } else if let Some(class) = selector.strip_prefix('.') {
            doc.get_elements_by_class_name(class)
        } else {
            doc.get_elements_by_tag_name(selector)
        }
    }
}

/// GC roots for JS values held only by the host state (timer/listener
/// callbacks and their closures, observer registrations, promises).
pub(super) fn listener_gc_roots(st: &NativeHostState, roots: &mut Vec<Value>) {
    roots.push(Value::Obj(st.doc_obj));
    roots.push(Value::Obj(st.global_obj));
    roots.push(Value::Obj(st.node_proto));
    if let Some(proto) = st.class_list_proto {
        roots.push(Value::Obj(proto));
    }
    for funcs in st.listeners.values() {
        roots.extend(funcs.iter().map(|entry| Value::Func(entry.func)));
        roots.extend(
            funcs
                .iter()
                .filter_map(|entry| entry.this_obj.map(Value::Obj)),
        );
        roots.extend(
            funcs
                .iter()
                .filter_map(|entry| entry.signal_obj.map(Value::Obj)),
        );
    }
    for funcs in st.worker_listeners.values() {
        roots.extend(funcs.iter().map(|(_, func)| Value::Func(*func)));
    }
    for &(_, _, _, func) in &st.timers {
        roots.push(Value::Func(func));
    }
    for &(_, func) in &st.raf_timers {
        roots.push(Value::Func(func));
    }
    for (observer, func) in &st.mutation_callbacks {
        roots.push(Value::Obj(*observer));
        roots.push(Value::Func(*func));
    }
    #[cfg(feature = "native-vm")]
    for observer in st.intersection_configs.keys() {
        roots.push(Value::Obj(*observer));
    }
    for &(_, promise) in &st.when_defined {
        roots.push(Value::Obj(promise));
    }
    for &(list, _) in &st.class_lists {
        roots.push(Value::Obj(list));
    }
    for reaction in &st.custom_reactions {
        roots.extend(reaction.args.iter().copied());
    }
}
