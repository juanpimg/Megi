//! Lazy construction of the native JavaScript realm.
//!
//! Building the realm used to happen in `JsRuntime::with_document_realm`,
//! costing ~1.6 s of debug scripting on pages that never enable the native
//! engine (measured on `tests/fixtures/real-sites/rust.html`). It is now built
//! on the first `set_native_engine(true)`.

use super::core::{
    SPARE_NODE_OBJECTS, SPARE_STRING_OBJECTS, SPARE_STYLE_OBJECTS, install_node_methods,
    install_style_methods,
};
use super::native_realm_extras::install_geometry_and_record_objects;
use super::*;
use megi_js_native::Value;

impl JsRuntime {
    /// Builds the native realm once; a no-op afterwards.
    pub(super) fn ensure_native_realm(&mut self) {
        if self.native_realm.is_some() {
            return;
        }
        let native_state = self
            .native_state
            .clone()
            .expect("native state installed with the runtime");
        let native_document = crate::host::host_ref(&self.context)
            .expect("JavaScript host installed in context")
            .document
            .clone();
        let mut native_realm = megi_js_native::Interpreter::new(megi_js_native::Budget::default());
        {
            let doc = crate::host::host_ref(&self.context)
                .expect("JavaScript host installed in context")
                .document
                .clone();
            native_state.lock().expect("native state lock").document = Some(doc);
        }
        native_realm.set_host(Box::new(
            crate::runtime_native_host::RuntimeNativeHost::new(std::sync::Arc::clone(
                &native_state,
            )),
        ));
        install_geometry_and_record_objects(&mut native_realm, &native_state);
        native_realm.define_native("__megi_mo_register", 400);
        native_realm.define_native("__megi_mo_observe", 401);
        native_realm.define_native("__megi_mo_disconnect", 402);
        native_realm.define_native("__megi_mo_take", 403);
        native_realm.define_native("__megi_remove_attribute", 415);
        native_realm
            .eval(
                r#"
                var __megi_observer_callbacks = [];
                var __megi_observer_objects = [];
                var MutationObserver = function(callback) {
                    if (__megi_observer_callbacks.length >= 1024) {
                        throw new RangeError('Maximum observer registrations exceeded');
                    }
                    var id = __megi_observer_callbacks.length;
                    __megi_mo_register(this, this, callback);
                    __megi_observer_callbacks.push(callback);
                    __megi_observer_objects.push(this);
                    this.observe = function(target, options) {
                        var opts = options;
                        __megi_mo_observe(id, target,
                            !!(opts && opts.childList),
                            !!(opts && opts.attributes),
                            !!(opts && opts.attributeOldValue),
                            !!(opts && opts.subtree));
                    };
                    this.disconnect = function() { __megi_mo_disconnect(id); };
                    this.takeRecords = function() { return __megi_mo_take(id); };
                };
                var Event = function(type) { this.type = type; };
                var CustomEvent = function(type, init) { this.type = type; this.detail = init && init.detail; };
                var FocusEvent = function(type) { this.type = type; };
                var KeyboardEvent = function(type, init) {
                    this.type = type;
                    this.key = init && init.key;
                    this.code = init && init.code;
                };
                var InputEvent = function(type, init) {
                    this.type = type;
                    this.data = init && init.data;
                    this.inputType = init && init.inputType;
                };
                Object.setPrototypeOf(FocusEvent.prototype, Event.prototype);
                Object.setPrototypeOf(KeyboardEvent.prototype, Event.prototype);
                Object.setPrototypeOf(InputEvent.prototype, Event.prototype);
                var Worker = function() { this.postMessage = function() {}; };
                var __megi_remove_attr = function(value) {
                    return __megi_remove_attribute(this, value && value.name ? value.name : value);
                };
                var __megi_record_arrays = [[], [], [], [], [], [], [], []];
                var __megi_record_objects = [
                    {}, {}, {}, {}, {}, {}, {}, {},
                    {}, {}, {}, {}, {}, {}, {}, {},
                    {}, {}, {}, {}, {}, {}, {}, {},
                    {}, {}, {}, {}, {}, {}, {}, {},
                    {}, {}, {}, {}, {}, {}, {}, {},
                    {}, {}, {}, {}, {}, {}, {}, {},
                    {}, {}, {}, {}, {}, {}, {}, {},
                    {}, {}, {}, {}, {}, {}, {}, {}
                ];
                "#,
                "native-observer-prelude.js",
            )
            .expect("native observer prelude");
        let object_at = |realm: &mut megi_js_native::Interpreter, expr: &str| -> Option<u32> {
            match realm.eval(expr, "native-object-lookup").ok()? {
                Value::Object(id) => Some(id),
                _ => None,
            }
        };
        let remove_attr = native_realm
            .eval("__megi_remove_attr", "native-remove-attr")
            .ok();
        let mut record_arrays = Vec::new();
        for index in 0..8 {
            let id = object_at(&mut native_realm, &format!("__megi_record_arrays[{index}]"))
                .expect("record array");
            record_arrays.push(id);
            native_realm
                .define_getter(id, "length", 606)
                .expect("record array length getter");
            for field in 0..8 {
                native_realm
                    .define_getter(id, &field.to_string(), 607 + field)
                    .expect("record array index getter");
            }
        }
        let mut record_objects = Vec::new();
        for index in 0..64 {
            let id = object_at(
                &mut native_realm,
                &format!("__megi_record_objects[{index}]"),
            )
            .expect("record object");
            record_objects.push(id);
            for (field, name) in [
                "type",
                "target",
                "attributeName",
                "oldValue",
                "addedNodes",
                "removedNodes",
            ]
            .into_iter()
            .enumerate()
            {
                native_realm
                    .define_getter(id, name, 600 + field as u32)
                    .expect("record field getter");
            }
        }
        // One prototype per interface: wrappers inherit the methods and accessors
        // instead of copying hundreds of properties each.
        let node_prototype = native_realm.create_object();
        install_node_methods(&mut native_realm, node_prototype, remove_attr.as_ref());
        let mut spare_objects = Vec::new();
        for _ in 0..SPARE_NODE_OBJECTS {
            spare_objects.push(native_realm.create_object_with_prototype(node_prototype));
        }
        // CSSOM §6.6.1: every element handle has a CSSStyleDeclaration with an
        // indexed getter over property names. Pre-create them for spare nodes
        // because document.createElement() can happen inside a native script.
        let style_prototype = native_realm.create_object();
        native_realm
            .define_setter(style_prototype, "backgroundColor", 680)
            .expect("style.backgroundColor setter");
        native_realm
            .define_getter(style_prototype, "length", 692)
            .expect("style.length getter");
        for index in 0..8 {
            native_realm
                .define_getter(style_prototype, &index.to_string(), 693 + index)
                .expect("style index getter");
        }
        install_style_methods(&mut native_realm, style_prototype);
        let mut spare_style_objects = Vec::new();
        let mut spare_style_lists = Vec::new();
        for _ in 0..SPARE_STYLE_OBJECTS {
            let style = native_realm.create_object_with_prototype(style_prototype);
            spare_style_objects.push(style);
            spare_style_lists.push((style, Vec::new()));
        }
        let mut computed_style_objects = Vec::new();
        for _ in 0..SPARE_STYLE_OBJECTS {
            computed_style_objects.push(native_realm.create_object_with_prototype(style_prototype));
        }
        let string_list_prototype = native_realm.create_object();
        native_realm
            .define_getter(string_list_prototype, "length", 692)
            .expect("DOMTokenList.length getter");
        for index in 0..256 {
            native_realm
                .define_getter(string_list_prototype, &index.to_string(), 693 + index)
                .expect("DOMTokenList index getter");
        }
        for method in ["forEach", "entries", "keys", "values"] {
            native_realm
                .set_property(string_list_prototype, method, Value::Native(690))
                .expect("DOMTokenList iterator method");
        }
        let mut string_objects = Vec::new();
        for _ in 0..SPARE_STRING_OBJECTS {
            string_objects.push(native_realm.create_object_with_prototype(string_list_prototype));
        }
        let mut id_objects = Vec::new();
        let mut seen_ids = HashSet::new();
        for node_id in native_document.descendants(native_document.root()) {
            let Some(id) = native_document
                .node(node_id)
                .as_element()
                .and_then(|element| element.get_attribute("id"))
                .map(str::to_owned)
            else {
                continue;
            };
            // Duplicate ids keep the first element in document order, like getElementById.
            if !seen_ids.insert(id.clone()) {
                continue;
            }
            let handle = native_realm.create_object_with_prototype(node_prototype);
            let style_handle = native_realm.create_object();
            native_realm
                .set_property(handle, "style", Value::Object(style_handle))
                .expect("element.style placeholder");
            id_objects.push((id, handle, node_id));
        }
        let doc_object = native_realm.create_object();
        install_node_methods(&mut native_realm, doc_object, remove_attr.as_ref());
        native_realm
            .define_getter(doc_object, "currentScript", 970)
            .expect("document.currentScript getter");
        native_realm
            .set_property(doc_object, "write", Value::Native(300))
            .expect("document.write native");
        native_realm
            .set_property(doc_object, "writeln", Value::Native(301))
            .expect("document.writeln native");
        native_realm
            .set_property(doc_object, "createElement", Value::Native(410))
            .expect("createElement native");
        native_realm
            .set_property(doc_object, "createTextNode", Value::Native(411))
            .expect("createTextNode native");
        native_realm
            .set_property(doc_object, "createDocumentFragment", Value::Native(998))
            .expect("createDocumentFragment native");
        native_realm
            .set_property(doc_object, "normalize", Value::Native(419))
            .expect("document.normalize native");
        native_realm
            .set_property(doc_object, "querySelectorAll", Value::Native(623))
            .expect("document.querySelectorAll native");
        native_realm
            .set_property(doc_object, "getElementById", Value::Native(700))
            .expect("document.getElementById native");
        native_realm
            .define_getter(doc_object, "activeElement", 676)
            .expect("document.activeElement getter");
        native_realm
            .define_getter(doc_object, "readyState", 127)
            .expect("document.readyState getter");
        native_realm.define_global_value("document", Value::Object(doc_object));
        let html = crate::host::host_ref(&self.context)
            .expect("JavaScript host installed in context")
            .document
            .children(
                crate::host::host_ref(&self.context)
                    .expect("host")
                    .document
                    .root(),
            )
            .next()
            .unwrap_or_else(|| {
                crate::host::host_ref(&self.context)
                    .expect("host")
                    .document
                    .root()
            });
        let body = crate::host::host_ref(&self.context)
            .expect("JavaScript host installed in context")
            .document
            .body()
            .unwrap_or(html);
        let body_object = native_realm.create_object_with_prototype(node_prototype);
        native_realm
            .set_property(doc_object, "body", Value::Object(body_object))
            .expect("document.body native");
        let document_element_object = native_realm.create_object_with_prototype(node_prototype);
        native_realm
            .set_property(
                doc_object,
                "documentElement",
                Value::Object(document_element_object),
            )
            .expect("document.documentElement native");
        // WHATWG HTML §7.2: `window` is the global object, so properties
        // installed on it are bare globals (`window.__log = []; __log.push(1)`).
        let window_object = match native_realm.global_value("globalThis") {
            Value::Object(handle) => handle,
            _ => native_realm.create_object(),
        };
        native_realm
            .set_property(window_object, "print", Value::Native(640))
            .expect("window.print native");
        // CSSOM View §3: viewport metrics are accessors, not snapshots.
        for (name, id) in [
            ("innerWidth", 120),
            ("innerHeight", 121),
            ("devicePixelRatio", 122),
            ("pageXOffset", 123),
            ("pageYOffset", 124),
        ] {
            native_realm
                .define_getter(window_object, name, id)
                .expect("viewport getter");
        }
        native_realm.define_global_value("window", Value::Object(window_object));
        // HTML §7.1.1: `self` is another alias of the global object (bundles
        // write `self.webpackChunk = ...`).
        native_realm.define_global_value("self", Value::Object(window_object));
        native_realm.define_native("__megi_scroll_to", 125);
        native_realm.define_native("__megi_scroll_by", 126);
        native_realm
            .eval(
                r#"
                window.scrollTo = function (a, b) {
                    if (a && typeof a === 'object') { __megi_scroll_to(a.left, a.top); }
                    else { __megi_scroll_to(a, b); }
                };
                window.scrollBy = function (a, b) {
                    if (a && typeof a === 'object') { __megi_scroll_by(a.left, a.top); }
                    else { __megi_scroll_by(a, b); }
                };
                "#,
                "native-window-prelude.js",
            )
            .expect("native window prelude");
        let location_object = native_realm.create_object();
        native_realm
            .define_setter(location_object, "href", 650)
            .expect("location.href setter");
        for (name, id) in [("assign", 652), ("replace", 653), ("reload", 654)] {
            native_realm
                .set_property(location_object, name, Value::Native(id))
                .expect("location method native");
        }
        native_realm.define_global_value("location", Value::Object(location_object));
        let history_object = native_realm.create_object();
        for (name, id) in [("pushState", 651), ("replaceState", 655)] {
            native_realm
                .set_property(history_object, name, Value::Native(id))
                .expect("history method native");
        }
        native_realm.define_global_value("history", Value::Object(history_object));
        let mut storage_objects = Vec::new();
        for (name, session) in [("localStorage", false), ("sessionStorage", true)] {
            let storage = native_realm.create_object();
            for (method, id) in [
                ("setItem", 990),
                ("getItem", 991),
                ("removeItem", 992),
                ("clear", 993),
                ("key", 994),
            ] {
                native_realm
                    .set_property(storage, method, Value::Native(id))
                    .expect("storage method native");
            }
            native_realm
                .define_getter(storage, "length", 995)
                .expect("storage.length getter");
            native_realm.define_global_value(name, Value::Object(storage));
            storage_objects.push((storage, session));
        }
        native_realm.define_global_value("getComputedStyle", Value::Native(950));
        let media_prototype = native_realm.create_object();
        native_realm
            .define_getter(media_prototype, "media", 968)
            .expect("MediaQueryList.media getter");
        native_realm
            .define_getter(media_prototype, "matches", 969)
            .expect("MediaQueryList.matches getter");
        for (method, id) in [("addListener", 128), ("removeListener", 129)] {
            native_realm
                .set_property(media_prototype, method, Value::Native(id))
                .expect("MediaQueryList listener method");
        }
        let mut media_query_objects = Vec::new();
        for _ in 0..64 {
            media_query_objects.push(native_realm.create_object_with_prototype(media_prototype));
        }
        native_realm.define_native("matchMedia", 967);
        for (name, id) in [
            ("setTimeout", 660),
            ("setInterval", 661),
            ("clearTimeout", 662),
            ("clearInterval", 663),
            ("requestAnimationFrame", 664),
            ("cancelAnimationFrame", 665),
        ] {
            native_realm.define_global_value(name, Value::Native(id));
            native_realm
                .set_property(window_object, name, Value::Native(id))
                .expect("window timer function");
        }
        native_realm.define_native("__megi_classListOp", 1268);
        native_realm
            .set_property(window_object, "addEventListener", Value::Native(670))
            .expect("window.addEventListener native");
        native_realm
            .set_property(window_object, "__takeEventListener", Value::Native(673))
            .expect("window event accessor");
        let targets = spare_objects
            .iter()
            .copied()
            .chain([
                body_object,
                document_element_object,
                doc_object,
                window_object,
            ])
            .chain(id_objects.iter().map(|(_, handle, _)| *handle))
            .collect::<Vec<_>>();
        super::native_realm_extras::install_native_preludes(
            &mut native_realm,
            &targets,
            &string_objects,
        );
        {
            let mut shared = native_state.lock().expect("native state lock");
            shared.document_object = Some(doc_object);
            shared
                .node_objects
                .push((doc_object, native_document.root()));
            shared.media_query_objects = media_query_objects;
            shared.media_prototype = Some(media_prototype);
            shared.computed_style_objects = computed_style_objects;
            shared.node_objects.push((body_object, body));
            shared.node_objects.push((document_element_object, html));
            for (id, handle, node) in id_objects {
                shared.node_objects.push((handle, node));
                shared.id_objects.push((id, handle));
            }
            shared.record_arrays = record_arrays;
            shared.record_objects = record_objects;
            shared.record_snapshots = vec![Vec::new(); 8];
            for (index, style) in spare_style_objects.into_iter().enumerate() {
                if let Some(handle) = spare_objects.get(index).copied() {
                    shared.style_objects.push((handle, style));
                }
            }
            shared.string_lists.extend(spare_style_lists);
            shared.spare_objects = spare_objects;
            shared.string_objects = string_objects;
            shared.storage_objects = storage_objects;
            shared.node_prototype = Some(node_prototype);
            shared.style_prototype = Some(style_prototype);
            shared.string_list_prototype = Some(string_list_prototype);
        }
        self.native_realm = Some(native_realm);
    }
}
