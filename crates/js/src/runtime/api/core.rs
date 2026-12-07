// ARCH-EXCEPTION(#1189): native realm setup/prelude stays here until the
// engine-native bridge is split into its own module in follow-up #1189.
use super::*;
use megi_js_native::Value;

/// HTML §8.1.3.1: an uncaught exception is reported to `document.onerror` and
/// `window.onerror` with the five legacy arguments.
const UNCAUGHT_ERROR_PRELUDE: &str = r#"
(function () {
    var message = __megi_uncaught_message;
    var source = __megi_uncaught_source;
    var error;
    try { error = new Error(message); } catch (e) { error = message; }
    var handlers = [document.onerror, window.onerror];
    for (var i = 0; i < handlers.length; i++) {
        var handler = handlers[i];
        if (typeof handler === 'function') {
            try { handler(message, source, 1, 1, error); } catch (e) {}
        }
    }
})();
"#;

/// Pre-created node wrappers kept in the pool. The pool is replenished before
/// every native evaluation, so a long-lived realm never runs out (running out
/// used to surface as "undefined is not a function").
const SPARE_NODE_OBJECTS: usize = 1024;
/// Pre-created CSSStyleDeclaration wrappers.
const SPARE_STYLE_OBJECTS: usize = 256;
/// Pre-created DOMTokenList wrappers.
const SPARE_STRING_OBJECTS: usize = 64;

/// Installs the DOM subset methods on a pre-created node object handle.
fn install_node_methods(
    realm: &mut megi_js_native::Interpreter,
    object: u32,
    remove_attr: Option<&Value>,
) {
    for (name, id) in [
        ("appendChild", 412),
        ("setAttribute", 413),
        ("getAttributeNode", 414),
        ("getAttribute", 622),
        ("getBoundingClientRect", 951),
        ("getClientRects", 966),
        ("querySelectorAll", 623),
        ("matches", 996),
        ("cloneNode", 997),
        ("compareDocumentPosition", 1267),
        ("getRootNode", 1261),
        ("isSameNode", 1262),
        ("contains", 1263),
        ("hasChildNodes", 1264),
        ("insertAdjacentHTML", 416),
        ("insertAdjacentText", 417),
        ("normalize", 418),
        // WHATWG DOM §2.9: every EventTarget exposes addEventListener.
        ("addEventListener", 670),
        ("removeEventListener", 671),
    ] {
        realm
            .set_property(object, name, Value::Native(id))
            .expect("node method");
    }
    realm
        .define_setter(object, "innerHTML", 302)
        .expect("innerHTML setter");
    realm
        .define_setter(object, "textContent", 960)
        .expect("textContent setter");
    for (name, id) in [
        ("offsetWidth", 961),
        ("offsetHeight", 962),
        ("clientWidth", 963),
        ("clientHeight", 964),
    ] {
        realm
            .define_getter(object, name, id)
            .expect("element metric getter");
    }
    realm
        .define_getter(object, "firstChild", 620)
        .expect("firstChild getter");
    // WHATWG DOM §4.4: Node/Element accessors shared by every wrapper.
    for (name, id) in [
        ("nodeType", 971),
        ("tagName", 972),
        ("id", 973),
        ("className", 974),
        ("textContent", 975),
        ("childNodes", 976),
        ("children", 977),
        ("nextSibling", 978),
        ("previousSibling", 979),
        ("lastChild", 1266),
        ("parentElement", 999),
        ("firstElementChild", 1256),
        ("lastElementChild", 1257),
        ("nextElementSibling", 1258),
        ("previousElementSibling", 1259),
        ("childElementCount", 1260),
    ] {
        realm.define_getter(object, name, id).expect("node getter");
    }
    realm
        .define_setter(object, "id", 1265)
        .expect("element.id setter");
    realm
        .define_getter(object, "length", 630)
        .expect("NodeList.length getter");
    realm
        .define_setter(object, "className", 681)
        .expect("element.className setter");
    realm
        .define_getter(object, "classList", 691)
        .expect("element.classList getter");
    realm
        .define_getter(object, "style", 949)
        .expect("element.style getter");
    // WHATWG DOM §4.4: the tree parent drives event propagation and tree walks.
    realm
        .define_getter(object, "parentNode", 988)
        .expect("node.parentNode getter");
    for index in 0..256 {
        realm
            .define_getter(object, &index.to_string(), 1000 + index)
            .expect("NodeList index getter");
    }
    realm
        .define_setter(object, "outerHTML", 421)
        .expect("outerHTML setter");
    if let Some(method) = remove_attr {
        realm
            .set_property(object, "removeAttributeNode", method.clone())
            .expect("removeAttributeNode method");
    }
}

/// CSSOM §6.6.1: methods of one pooled `CSSStyleDeclaration` object.
fn install_style_methods(interpreter: &mut megi_js_native::Interpreter, style: u32) {
    interpreter
        .set_property(style, "setProperty", Value::Native(680))
        .expect("style setProperty");
    interpreter
        .set_property(style, "getPropertyValue", Value::Native(130))
        .expect("style getPropertyValue");
}

impl JsRuntime {
    /// Creates a runtime for an empty HTML document.
    pub fn new() -> Result<Self, JsError> {
        let mut document = Document::new();
        // Provide a minimal document shell so bindings always have html/head/body.
        let html = document.create_element(Namespace::Html, "html", vec![]);
        let head = document.create_element(Namespace::Html, "head", vec![]);
        let body = document.create_element(Namespace::Html, "body", vec![]);
        document.append_child(document.root(), html);
        document.append_child(html, head);
        document.append_child(html, body);
        Self::with_document(document, "about:blank".to_string())
    }

    /// Creates a runtime around an existing document (single realm).
    pub fn with_document(document: Document, url: String) -> Result<Self, JsError> {
        Self::with_document_realm(document, url, false)
    }

    pub(crate) fn with_document_realm(
        document: Document,
        url: String,
        is_worker: bool,
    ) -> Result<Self, JsError> {
        // ARCH-EXCEPTION(#1853): Boa 0.22 ModuleLoader is stored as Rc<dyn ModuleLoader>.
        // Plan: #1853 — swap to arena handle if/when Boa accepts an owned loader.
        let native_document = document.clone();
        let module_loader = Rc::new(MegiModuleLoader {
            base_url: url.clone(),
            cache: RefCell::new(HashMap::new()),
            max_cache_entries: 256,
        });
        // ARCH-EXCEPTION(#1853): shared realm-local CSP flag (see runtime.rs).
        // Plan: #1853 — move into the ContextHost.
        let allow_eval = Rc::new(std::cell::Cell::new(true));
        let mut context = Context::builder()
            .module_loader(module_loader)
            .host_hooks(Rc::new(CspEvalHooks {
                allow_eval: Rc::clone(&allow_eval),
            }))
            .build()
            .map_err(|error| JsError::Internal(error.to_string()))?;
        // The Context is the single owner of the host cell; no thread-local mirror.
        crate::host::install_host(
            &mut context,
            // ARCH-EXCEPTION(#1853): the sole documented ContextHost owner of JS state.
            Rc::new(RefCell::new(Host::new(document, url))),
        );
        // Make the immutable provider slot reachable from every binding.
        crate::providers::install_providers(
            &mut context,
            crate::providers::HostProviders::default(),
        );
        if is_worker {
            install_bare_worker_globals(&mut context)?;
        } else {
            install_globals(&mut context)?;
        }
        let native_state = std::sync::Arc::new(std::sync::Mutex::new(
            crate::runtime_native_host::NativeRuntimeState::default(),
        ));
        // Boa stays the production default until the native engine is validated
        // end-to-end; `set_native_engine(true)` opts a realm into the native one.
        native_state.lock().expect("native state lock").force_boa = true;
        let mut native_realm = megi_js_native::Interpreter::new(megi_js_native::Budget::default());
        {
            let doc = crate::host::host_ref(&context)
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
        {
            let rect_object = native_realm.create_object();
            for (name, id) in [
                ("x", 952),
                ("y", 953),
                ("width", 954),
                ("height", 955),
                ("left", 956),
                ("top", 957),
                ("right", 958),
                ("bottom", 959),
            ] {
                native_realm
                    .define_getter(rect_object, name, id)
                    .expect("rect getter");
            }
            native_state.lock().expect("native state lock").rect_object = Some(rect_object);
            // Geometry Interfaces §4: DOMRectList has an indexed getter, so
            // spread and for...of enumerate the rects from the same snapshot.
            let rect_list = native_realm.create_object();
            native_realm
                .define_getter(rect_list, "length", 630)
                .expect("DOMRectList.length getter");
            for index in 0..8 {
                let name = format!("{index}");
                native_realm
                    .define_getter(rect_list, &name, 980 + index)
                    .expect("DOMRectList index getter");
            }
            native_realm
                .set_property(rect_list, "item", Value::Native(980))
                .expect("DOMRectList.item");
            native_state
                .lock()
                .expect("native state lock")
                .client_rects_list = Some(rect_list);
        }
        // WHATWG DOM §4.3.4.2: record arrays exposed by takeRecords() need a
        // stable snapshot slot with length and indexed getters.
        {
            let mut state = native_state.lock().expect("native state lock");
            for slot in 0..8 {
                let array = native_realm.create_object();
                native_realm
                    .define_getter(array, "length", 606)
                    .expect("record array length getter");
                for index in 0..8 {
                    let name = format!("{index}");
                    native_realm
                        .define_getter(array, &name, 607 + index)
                        .expect("record array index getter");
                }
                state.record_snapshots.push(Vec::new());
                state.record_arrays.push(array);
                for index in 0..8 {
                    let record = native_realm.create_object();
                    for (name, id) in [
                        ("type", 600),
                        ("target", 601),
                        ("attributeName", 602),
                        ("oldValue", 603),
                    ] {
                        native_realm
                            .define_getter(record, name, id)
                            .expect("mutation record getter");
                    }
                    state.record_objects.push(record);
                    state.record_owners.push((record, slot, index));
                }
            }
        }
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
        let html = crate::host::host_ref(&context)
            .expect("JavaScript host installed in context")
            .document
            .children(
                crate::host::host_ref(&context)
                    .expect("host")
                    .document
                    .root(),
            )
            .next()
            .unwrap_or_else(|| {
                crate::host::host_ref(&context)
                    .expect("host")
                    .document
                    .root()
            });
        let body = crate::host::host_ref(&context)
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
        // Reuse the engine-agnostic gap-API prelude (URL, Blob, Intl, TextEncoder,
        // queueMicrotask, ...). It is pure ES5 guarded by `typeof`, so anything
        // whose host function is absent simply stays undefined.
        let mut gap_source = String::from("try {\n");
        gap_source.push_str(include_str!("../gap_apis/prelude_a.js"));
        gap_source.push_str(include_str!("../gap_apis/prelude_b.js"));
        gap_source.push_str(
            "\n} catch (error) { console.error('native gap prelude: ' + (error && error.message)); }",
        );
        let _ = native_realm.eval(&gap_source, "<native-gap-apis>");
        // WHATWG DOM §2.9: the native realm's EventTarget is the JS prelude, so
        // Rust and script dispatch share one listener registry and path walk.
        native_realm
            .eval(include_str!("../native_realm_events.js"), "<native-events>")
            .expect("native event prelude");
        let closest = native_realm
            .eval("__megi_closest", "<native-events>")
            .expect("closest");
        let has_attribute = native_realm
            .eval("__megi_hasAttribute", "<native-events>")
            .expect("hasAttribute");
        let toggle_attribute = native_realm
            .eval("__megi_toggleAttribute", "<native-events>")
            .expect("toggleAttribute");
        let attach_shadow = native_realm
            .eval("__megi_attachShadow", "<native-events>")
            .expect("attachShadow");
        let item = native_realm
            .eval("__megi_item", "<native-events>")
            .expect("item");
        let query_selector = native_realm
            .eval("__megi_querySelector", "<native-events>")
            .expect("querySelector");
        let event_methods = [
            (
                "addEventListener",
                native_realm
                    .eval("__megi_addEventListener", "<native-events>")
                    .expect("addEventListener"),
            ),
            (
                "removeEventListener",
                native_realm
                    .eval("__megi_removeEventListener", "<native-events>")
                    .expect("removeEventListener"),
            ),
            (
                "dispatchEvent",
                native_realm
                    .eval("__megi_dispatchEvent", "<native-events>")
                    .expect("dispatchEvent"),
            ),
        ];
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
        for object in targets {
            for (name, function) in &event_methods {
                native_realm
                    .set_property(object, name, function.clone())
                    .expect("event method");
            }
            native_realm
                .set_property(object, "closest", closest.clone())
                .expect("closest method");
            native_realm
                .set_property(object, "hasAttribute", has_attribute.clone())
                .expect("hasAttribute method");
            native_realm
                .set_property(object, "toggleAttribute", toggle_attribute.clone())
                .expect("toggleAttribute method");
            native_realm
                .set_property(object, "attachShadow", attach_shadow.clone())
                .expect("attachShadow method");
            native_realm
                .set_property(object, "shadowRoot", Value::Null)
                .expect("shadowRoot property");
            native_realm
                .set_property(object, "item", item.clone())
                .expect("item method");
            native_realm
                .set_property(object, "querySelector", query_selector.clone())
                .expect("querySelector method");
        }
        // WHATWG DOM §7.1: DOMTokenList mutators live on the pooled classList
        // objects; the JS wrappers validate tokens before the host mutates the
        // class attribute.
        for (name, function_name) in [
            ("contains", "__megi_classListContains"),
            ("add", "__megi_classListAdd"),
            ("remove", "__megi_classListRemove"),
            ("toggle", "__megi_classListToggle"),
        ] {
            let function = native_realm
                .eval(function_name, "<native-events>")
                .expect("classList method");
            for object in &string_objects {
                native_realm
                    .set_property(*object, name, function.clone())
                    .expect("classList method");
                native_realm
                    .set_property(*object, "item", item.clone())
                    .expect("classList item");
            }
        }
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

        context.set_optimizer_options(boa_engine::optimizer::OptimizerOptions::empty());
        Ok(Self {
            context,
            budget: Budget::default(),
            allow_eval,
            last_error: None,
            script_cache: ScriptCache::new(),
            source_cache: Arc::new(crate::ScriptSourceCache::new()),
            native_realm: Some(native_realm),
            native_state: Some(native_state),
            native_console: Vec::new(),
        })
    }

    /// Controls whether dynamic code evaluation (`eval`, `new Function`) is permitted (#1526).
    pub fn set_allow_eval(&self, allow: bool) {
        self.allow_eval.set(allow);
    }

    /// Replaces the execution budget used by subsequent `eval` calls.
    pub fn set_budget(&mut self, budget: Budget) {
        self.budget = budget;
        apply_budget(&mut self.context, &budget);
    }

    /// Returns the current budget.
    pub const fn budget(&self) -> Budget {
        self.budget
    }

    /// Read-only access to the document.
    pub fn document(&self) -> std::cell::Ref<'_, Document> {
        // The host is installed in the Context at construction, so the outer
        // borrow cannot fail; `borrow()` on the old cell only panicked on
        // re-entry, which this path never does.
        let host = host_ref(&self.context).expect("JavaScript host installed in context");
        std::cell::Ref::map(host, |host| &host.document)
    }

    /// Mutable access to the document, borrowed from the context's host cell.
    pub fn document_mut(&mut self) -> std::cell::RefMut<'_, Document> {
        let host = host_cell(&mut self.context).expect("JavaScript host installed in context");
        std::cell::RefMut::map(host, |host| &mut host.document)
    }

    /// Snapshot of the canvas 2D surfaces created by scripts (#1545), keyed by `<canvas>` node.
    pub fn canvas_surfaces(
        &self,
    ) -> std::collections::HashMap<megi_core::NodeId, crate::canvas::CanvasSurface> {
        host_ref(&self.context)
            .map(|host| host.canvas_store.clone_surfaces())
            .unwrap_or_default()
    }

    /// Seeds decoded media metadata onto a `<video>` or `<audio>` node (`HTMLMediaElement`, M6#6).
    pub fn seed_media_metadata(&mut self, node: NodeId, metadata: crate::runtime::MediaMetadata) {
        let _ = with_context_host(&mut self.context, |host| {
            host.media.seed_metadata(node, metadata);
        });
    }

    /// Current playback timestamp (`currentTime` seconds) per active `<video>`/`<audio>` node (M6#6).
    pub fn media_playback_positions(&self) -> HashMap<NodeId, f64> {
        host_ref(&self.context)
            .map(|host| host.media.playback_positions())
            .unwrap_or_default()
    }

    /// Seeds origin-scoped permission states for `navigator.permissions` and `Notification` (M11#2).
    pub fn set_permission_grants(&mut self, grants: Vec<crate::host::PermissionGrant>) {
        let _ = with_context_host(&mut self.context, |host| {
            host.permission_grants = grants;
        });
    }

    /// Drains notifications queued by `new Notification(...)` while permission was `"granted"`.
    pub fn take_notifications(&mut self) -> Vec<crate::host::HostNotification> {
        with_context_host(&mut self.context, |host| {
            std::mem::take(&mut host.notifications)
        })
        .unwrap_or_default()
    }

    /// Number of `window.print()` invocations recorded in this realm (WHATWG HTML §8.9.2).
    pub fn print_requests(&self) -> u32 {
        host_ref(&self.context)
            .map(|host| host.print_requests)
            .unwrap_or(0)
    }

    /// Enables or disables `ExecutionProfile::Performance` capabilities (WebGPU, M10#1).
    pub fn set_performance_profile(&mut self, enabled: bool) {
        let _ = with_context_host(&mut self.context, |host| {
            host.performance_profile = enabled;
        });
    }

    /// Attaches a host [`crate::host::XrDeviceAdapter`] to back `navigator.xr` (M10#2).
    pub fn set_xr_device_adapter(
        &mut self,
        adapter: std::sync::Arc<dyn crate::host::XrDeviceAdapter>,
    ) {
        let _ = with_context_host(&mut self.context, |host| {
            host.xr_adapter = Some(adapter);
        });
    }

    /// Installs a host media decode provider used by MSE segments.
    pub fn set_media_decode_provider(&mut self, provider: crate::MediaDecodeProvider) {
        let _ = with_context_host(&mut self.context, |host| {
            host.set_media_decode_provider(provider);
        });
    }

    /// Invokes the installed host media decode provider on `bytes` and `mime`.
    pub fn decode_media(
        &self,
        bytes: &[u8],
        mime: &str,
    ) -> Option<Result<crate::DecodedMediaView, String>> {
        host_ref(&self.context)
            .ok()
            .and_then(|host| host.decode_media(bytes, mime))
    }

    /// Snapshot of decoded MSE media streams bound to elements in this realm.
    #[must_use]
    pub fn mse_media(&self) -> crate::MseMediaStore {
        host_ref(&self.context)
            .map(|host| host.mse_media.clone())
            .unwrap_or_default()
    }

    /// Drains the captured `console.*` entries.
    pub fn take_console(&mut self) -> Vec<ConsoleEntry> {
        let mut entries =
            with_context_host(&mut self.context, |host| host.take_console()).unwrap_or_default();
        entries.append(&mut self.native_console);
        entries
    }

    /// Drains the `<script>` elements that scripts inserted and the host still has to run.
    ///
    /// Each entry is a "prepare the script element" request (WHATWG HTML §4.12.1); the host
    /// resolves `src`, enforces CSP, fetches the text and calls back into this realm. The
    /// element is already marked as started, so a second insertion never runs it twice.
    pub fn take_pending_scripts(&mut self) -> Vec<crate::host::PendingScript> {
        with_context_host(&mut self.context, |host| {
            std::mem::take(&mut host.pending_scripts)
        })
        .unwrap_or_default()
    }

    /// Counts the per-realm structures that can grow while a page runs.
    ///
    /// A render that dies of an allocation failure needs to know *which* table grew, and
    /// this is the cheap way to find out without a profiler (#perf-audit).
    pub fn host_usage(&mut self) -> crate::host::HostUsage {
        with_context_host(&mut self.context, |host| {
            let root = host.document.root();
            crate::host::HostUsage {
                nodes: host.nodes.len(),
                listeners: host.listeners.len(),
                observers: host.observers.len(),
                observer_records: host
                    .observers
                    .iter()
                    .map(|observer| observer.records.len())
                    .sum(),
                document_nodes: host.document.descendants_inclusive(root).count(),
                pending_scripts: host.pending_scripts.len(),
                console: host.console.len(),
            }
        })
        .unwrap_or_default()
    }

    /// Runs a full garbage collection over the realm, clearing cached compiled scripts first.
    pub fn collect_garbage(&mut self) {
        self.script_cache.clear();
        boa_engine::gc::force_collect();
    }

    /// Sets `document.title`.
    pub fn set_title(&mut self, title: impl Into<String>) {
        let _ = with_context_host(&mut self.context, |host| host.title = title.into());
    }

    /// Returns the last JS exception message, if any.
    pub fn last_error(&self) -> Option<&str> {
        self.last_error.as_deref()
    }

    /// Evaluates `script` and returns the completion value as a string (diagnostics).
    ///
    /// `source_name` is used for stack traces only (bounded to avoid huge source URLs).
    pub fn eval(&mut self, script: &str, source_name: &str) -> Result<String, JsError> {
        if script.len() > MAX_JS_SOURCE_BYTES {
            return Err(JsError::Budget("script source exceeds byte cap".to_owned()));
        }
        // One engine owns the whole realm: `set_native_engine` selects it. Mixing
        // Boa and native execution per script left callbacks and wrapper objects
        // in the wrong realm, which surfaced as "undefined is not a function" (#1189).
        let mut use_native = cfg!(feature = "engine-native");
        if let Some(state) = &self.native_state
            && state.lock().expect("native state lock").force_boa
        {
            use_native = false;
        }
        if use_native {
            let budget = megi_js_native::Budget::from(self.budget);
            let state = self.native_state.clone();
            let mut style_targets = Vec::new();
            if let Some(state) = &state {
                let mut shared = state.lock().expect("native state lock");
                style_targets = shared
                    .node_objects
                    .iter()
                    .filter(|(handle, _)| {
                        !shared.style_objects.iter().any(|(node, _)| node == handle)
                    })
                    .map(|(handle, _)| *handle)
                    .collect();
                let host = crate::host::host_ref(&self.context)
                    .expect("JavaScript host installed in context");
                let document = host.document.clone();
                // The embedder may have replaced the document through
                // `document_mut`: then every stored `NodeId` belongs to the old
                // arena and the wrapper tables must be rebound before use.
                if shared.document.as_ref().map(Document::root) != Some(document.root()) {
                    shared.rebind_document(document);
                } else {
                    shared.document = Some(document);
                }
                shared.current_script = host.current_script;
                shared.layout_provider = host.layout_provider.clone();
                shared.write_bytes = host.document_write_bytes;
                shared.max_write_bytes = host.max_document_write_bytes;
                shared.max_write_nodes = host.max_document_write_nodes;
                shared.write_warned = host.document_write_warned;
                shared.local_storage = host
                    .local_storage
                    .iter()
                    .map(|(key, value)| (key.clone(), value.clone()))
                    .collect();
                shared.session_storage = host
                    .session_storage
                    .iter()
                    .map(|(key, value)| (key.clone(), value.clone()))
                    .collect();
                let viewport = host
                    .viewport_provider
                    .as_ref()
                    .map(|provider| provider())
                    .unwrap_or_default();
                shared.viewport_width = f64::from(viewport.width);
                shared.viewport_height = f64::from(viewport.height);
                shared.device_pixel_ratio = viewport.device_pixel_ratio;
                shared.scroll_x = host.scroll_x;
                shared.scroll_y = host.scroll_y;
                shared.ready_state = host.ready_state.clone();
                shared.media_provider = host.media_provider.clone();
                shared.computed_style_provider = host.computed_style_provider.clone();
            }
            if let Some(realm) = &mut self.native_realm {
                // Replenish the wrapper pools. Wrappers are consumed for the
                // lifetime of the realm, so fixed pools eventually ran out and
                // host calls silently returned `undefined`.
                let mut style_prototype = None;
                if let Some(state) = &state
                    && let Ok(mut shared) = state.lock()
                {
                    if let Some(node_prototype) = shared.node_prototype {
                        while shared.spare_objects.len() < SPARE_NODE_OBJECTS {
                            let id = realm.create_object_with_prototype(node_prototype);
                            shared.spare_objects.push(id);
                        }
                    }
                    if let Some(string_prototype) = shared.string_list_prototype {
                        while shared.string_objects.len() < SPARE_STRING_OBJECTS {
                            let id = realm.create_object_with_prototype(string_prototype);
                            shared.string_objects.push(id);
                        }
                    }
                    if let Some(style_prototype) = shared.style_prototype {
                        while shared.computed_style_objects.len() < SPARE_STYLE_OBJECTS {
                            let id = realm.create_object_with_prototype(style_prototype);
                            shared.computed_style_objects.push(id);
                        }
                    }
                    if let Some(media_prototype) = shared.media_prototype {
                        while shared.media_query_objects.len() < 64 {
                            let id = realm.create_object_with_prototype(media_prototype);
                            shared.media_query_objects.push(id);
                        }
                    }
                    style_prototype = shared.style_prototype;
                }
                for handle in style_targets {
                    // CSSOM §6.6.1: the indexed getter enumerates property names.
                    let style = match style_prototype {
                        Some(prototype) => realm.create_object_with_prototype(prototype),
                        None => realm.create_object(),
                    };
                    if let Some(state) = &state {
                        let mut shared = state.lock().expect("native state lock");
                        let node = shared
                            .node_objects
                            .iter()
                            .find(|(id, _)| *id == handle)
                            .map(|(_, node)| *node);
                        let values = node
                            .and_then(|node| {
                                shared
                                    .document
                                    .as_ref()
                                    .and_then(|doc| doc.node(node).as_element())
                                    .and_then(|element| element.get_attribute("style"))
                            })
                            .unwrap_or_default()
                            .split(';')
                            .filter_map(|declaration| declaration.split_once(':'))
                            .map(|(name, _)| name.trim().to_owned())
                            .filter(|name| !name.is_empty())
                            .collect::<Vec<_>>();
                        shared.string_lists.push((style, values));
                    }
                    realm
                        .set_property(handle, "style", megi_js_native::Value::Object(style))
                        .expect("element.style");
                    if let Some(state) = &state {
                        state
                            .lock()
                            .expect("native state lock")
                            .style_objects
                            .push((handle, style));
                    }
                }
                realm.reset_budget(budget);
                let result = realm.eval(script, source_name).map(|v| v.to_js_string());
                if let Err(error) = &result {
                    // The prelude may mutate the document, so it must run before
                    // the state below is copied back to the Boa host.
                    let message = realm.error_message(error);
                    realm.define_global_value(
                        "__megi_uncaught_message",
                        Value::String(message.clone()),
                    );
                    realm.define_global_value(
                        "__megi_uncaught_source",
                        Value::String(source_name.to_owned()),
                    );
                    let _ = realm.eval(UNCAUGHT_ERROR_PRELUDE, "<uncaught>");
                    self.native_console.push(crate::host::ConsoleEntry {
                        level: "error".to_owned(),
                        message,
                    });
                }
                if let Some(state) = &state {
                    let mut shared = state.lock().expect("native state lock");
                    let warnings = std::mem::take(&mut shared.warnings);
                    let updated = shared.document.clone();
                    let write_bytes = shared.write_bytes;
                    let warned = shared.write_warned;
                    let native_observers = shared.observers.len();
                    let native_print_requests = shared.print_requests;
                    let native_location_assignments =
                        std::mem::take(&mut shared.location_assignments);
                    let native_location_replacements =
                        std::mem::take(&mut shared.location_replacements);
                    let native_location_reloads = std::mem::take(&mut shared.location_reloads);
                    let native_history_pushes = std::mem::take(&mut shared.history_pushes);
                    let native_history_replacements =
                        std::mem::take(&mut shared.history_replacements);
                    let native_local_storage = shared.local_storage.clone();
                    let native_session_storage = shared.session_storage.clone();
                    let native_timers = std::mem::take(&mut shared.timers);
                    let native_cancelled_timers = std::mem::take(&mut shared.cancelled_timers);
                    let native_scroll = (shared.scroll_x, shared.scroll_y);
                    let native_console_entries = std::mem::take(&mut shared.console_entries);
                    for (level, mut message) in native_console_entries {
                        crate::host::truncate_utf8(
                            &mut message,
                            crate::host::MAX_CONSOLE_MESSAGE_BYTES,
                        );
                        self.native_console
                            .push(crate::host::ConsoleEntry { level, message });
                    }
                    drop(shared);
                    crate::runtime::with_context_host(&mut self.context, |host| {
                        if let Some(document) = updated {
                            host.document = document;
                        }
                        host.scroll_x = native_scroll.0;
                        host.scroll_y = native_scroll.1;
                        host.document_write_bytes = write_bytes;
                        host.document_write_warned = warned;
                        host.print_requests =
                            host.print_requests.saturating_add(native_print_requests);
                        for url in native_location_assignments {
                            let resolved = host.resolve_url(&url);
                            if let Some(provider) = host.location_provider.as_ref() {
                                provider(crate::host::LocationAction::Assign(resolved));
                            }
                        }
                        for url in native_location_replacements {
                            let resolved = host.resolve_url(&url);
                            if let Some(provider) = host.location_provider.as_ref() {
                                provider(crate::host::LocationAction::Replace(resolved));
                            }
                        }
                        for _ in 0..native_location_reloads {
                            if let Some(provider) = host.location_provider.as_ref() {
                                provider(crate::host::LocationAction::Reload);
                            }
                        }
                        for (state, url) in native_history_pushes {
                            let url = url.map(|url| host.resolve_url(&url));
                            if let Some(provider) = host.history_provider.as_ref() {
                                provider(crate::host::HistoryAction::Push { state, url });
                            }
                        }
                        for (state, url) in native_history_replacements {
                            let url = url.map(|url| host.resolve_url(&url));
                            if let Some(provider) = host.history_provider.as_ref() {
                                provider(crate::host::HistoryAction::Replace { state, url });
                            }
                        }
                        host.local_storage.clear();
                        for (key, value) in native_local_storage {
                            host.local_storage.insert(key, value);
                        }
                        host.session_storage.clear();
                        for (key, value) in native_session_storage {
                            host.session_storage.insert(key, value);
                        }
                        let saver = host
                            .storage_provider
                            .as_ref()
                            .map(|provider| provider.save.clone());
                        if let Some(saver) = saver {
                            let local: Vec<(String, String)> = host
                                .local_storage
                                .iter()
                                .map(|(key, value)| (key.clone(), value.clone()))
                                .collect();
                            let session: Vec<(String, String)> = host
                                .session_storage
                                .iter()
                                .map(|(key, value)| (key.clone(), value.clone()))
                                .collect();
                            saver(crate::host::StorageKind::Local, &local);
                            saver(crate::host::StorageKind::Session, &session);
                        }
                        for (id, delay, repeat, animation) in native_timers {
                            let now = host.now_ms();
                            host.timers.push(crate::host::TimerEntry {
                                id,
                                due_ms: now.saturating_add(delay),
                                interval_ms: repeat.then_some(delay.max(1)),
                                animation,
                            });
                        }
                        for (id, animation) in native_cancelled_timers {
                            host.timers.cancel(id, animation);
                        }
                        if host.observers.len() < native_observers {
                            host.observers.resize_with(native_observers, || {
                                crate::host::ObserverRegistration {
                                    callback_slot: 0,
                                    object_slot: 0,
                                    targets: Vec::new(),
                                    records: Vec::new(),
                                }
                            });
                        }
                        for message in warnings {
                            host.push_console(crate::host::ConsoleEntry {
                                level: "warn".into(),
                                message,
                            });
                        }
                    });
                }
                if let Some(realm) = self.native_realm.as_mut() {
                    for (level, mut message) in realm.take_console_entries() {
                        crate::host::truncate_utf8(
                            &mut message,
                            crate::host::MAX_CONSOLE_MESSAGE_BYTES,
                        );
                        self.native_console
                            .push(crate::host::ConsoleEntry { level, message });
                    }
                }
                return result.map_err(crate::native::map_error);
            }
        }
        self.context
            .runtime_limits_mut()
            .set_loop_iteration_limit(self.budget.loop_iterations);
        self.context
            .runtime_limits_mut()
            .set_recursion_limit(self.budget.recursion_limit);
        self.context
            .runtime_limits_mut()
            .set_stack_size_limit(self.budget.stack_size_limit);

        let name: String = source_name.chars().take(MAX_SOURCE_NAME).collect();
        // Boa 0.22 rejects a line-leading comma in a declarator list; normalize user code.
        // The Arc keeps the normalized bytes alive across realms; compilation stays realm-local.
        let normalized = self
            .source_cache
            .get_or_insert(&name, &crate::source_preprocess::normalize_script(script));
        let parse_started = std::time::Instant::now();
        let profile = std::env::var_os("MEGI_PROFILE_EVAL").is_some();
        let result = self
            .script_cache
            .evaluate(&mut self.context, &name, &normalized);
        if profile {
            eprintln!(
                "eval: {:>9} B {:>8} ms {}",
                normalized.len(),
                parse_started.elapsed().as_millis(),
                name
            );
        }

        match result {
            Ok(value) => {
                self.mirror_declared_globals(&crate::source_scope::declared_globals(&normalized));
                self.last_error = None;
                let text = value.to_string(&mut self.context).map_or_else(
                    |_| "<unprintable>".to_string(),
                    |value| value.to_std_string_escaped(),
                );
                Ok(text)
            }
            Err(error) => {
                let message = error.to_string();
                let typed = JsError::classify(&message);
                let _ = crate::events::report_uncaught(&mut self.context, &message, &name);
                self.last_error = Some(message);
                Err(typed)
            }
        }
    }

    /// Mirrors a classic script's top-level lexical bindings onto the global object.
    ///
    /// ECMAScript keeps `class`, `let` and `const` script bindings in the global
    /// declarative record (ECMA-262 §9.1.1.4, §16.1.7), so `window.CartModel` is
    /// `undefined` even after `class CartModel{}` ran. Boa 0.22 compiles an
    /// identifier it cannot resolve at compile time into a global-object-only
    /// lookup, which makes a callback created *before* the declaration read
    /// `undefined` (real bundles do this: `$(document).ready(() => new CartModel)`).
    ///
    /// Each declared name that no own property shadows becomes an accessor that
    /// re-resolves the identifier, so both the earlier and the later script agree
    /// with the declarative record. Known divergence, matching no engine: the
    /// global object property is truthy where Chrome reports `undefined`.
    pub(crate) fn mirror_declared_globals(&mut self, names: &[String]) {
        if names.is_empty() {
            return;
        }
        let global = self.context.global_object();
        // One probe for every name in the script (`typeof` on TDZ throws).
        let mut probe = String::from("(function(){var r=[];");
        for name in names {
            probe.push_str("try{r.push(typeof ");
            probe.push_str(name);
            probe.push_str(")}catch(e){r.push('!')}");
        }
        probe.push_str("return r.join(',')})()");
        let probed = self
            .context
            .eval(Source::from_bytes(probe.as_bytes()).with_path(std::path::Path::new("probe")))
            .ok()
            .and_then(|value| value.to_string(&mut self.context).ok())
            .map(|text| text.to_std_string_escaped())
            .unwrap_or_default();
        let probed_types: Vec<&str> = probed.split(',').collect();
        for (index, name) in names.iter().enumerate() {
            if matches!(
                probed_types.get(index).copied(),
                None | Some("!") | Some("undefined")
            ) {
                continue;
            }
            let key = js_string!(name.as_str());
            let global = global.clone();
            if global
                .has_own_property(key.clone(), &mut self.context)
                .unwrap_or(true)
            {
                continue;
            }
            let getter = NativeFunction::from_copy_closure_with_captures(
                |_this, _arguments, name: &boa_engine::JsString, context| {
                    let source = name.to_std_string_escaped();
                    context
                        .eval(
                            Source::from_bytes(source.as_bytes())
                                .with_path(std::path::Path::new(&source)),
                        )
                        .or(Ok(JsValue::undefined()))
                },
                key.clone(),
            )
            .to_js_function(self.context.realm());
            let descriptor = PropertyDescriptor::builder()
                .get(getter)
                .enumerable(false)
                .configurable(true)
                .build();
            let _ = global.define_property_or_throw(key, descriptor, &mut self.context);
        }
    }

    /// Executes timers whose due time has arrived (real clock by default).
    pub fn run_tasks(&mut self, max_steps: usize) -> Result<usize, JsError> {
        let deadline = crate::events::now_ms();
        let result = crate::events::run_due_timers(&mut self.context, deadline, max_steps);
        if let Err(error) = &result {
            let message = error.to_string();
            let _ = crate::events::report_uncaught(&mut self.context, &message, "<timer>");
        }
        result
    }

    /// Installs the computed-style provider used by `window.getComputedStyle(element)`.
    ///
    /// The provider receives the live `Document` and the element `NodeId` and returns
    /// CSS property/value pairs (e.g. from `megi_css::ComputedStyle`). Without a provider,
    /// `getComputedStyle` falls back to the element's inline declarations (read-only).
    pub fn set_computed_style_provider(&mut self, provider: crate::host::ComputedStyleProvider) {
        if let Some(slot) = crate::providers::providers_mut(&mut self.context) {
            slot.computed_style = Some(provider.clone());
        }
        host_cell(&mut self.context)
            .expect("JavaScript host installed in context")
            .computed_style_provider = Some(provider);
    }

    /// Installs the provider used by `window.matchMedia(query).matches`.
    ///
    /// The provider receives the raw media-query string and returns whether it currently
    /// matches the host viewport. Without a provider every query reports `matches: false`.
    /// `change` events are not fired automatically (the host re-evaluates and can re-run
    /// scripts); `addListener`/`addEventListener` are accepted as no-ops.
    pub fn set_media_provider(&mut self, provider: crate::host::MediaProvider) {
        if let Some(slot) = crate::providers::providers_mut(&mut self.context) {
            slot.media = Some(provider.clone());
        }
        host_cell(&mut self.context)
            .expect("JavaScript host installed in context")
            .media_provider = Some(provider);
    }

    /// Installs the provider used by `window.innerWidth/innerHeight/devicePixelRatio`
    /// (and the base for `pageXOffset/pageYOffset`). Without a provider the documented
    /// default is 1280×720 at DPR 1.0.
    pub fn set_viewport_provider(&mut self, provider: crate::host::ViewportProvider) {
        // The provider's scroll offsets are the initial scroll position; `scrollTo`/
        // `scrollBy` then move the host-controlled offsets (exposed as pageX/YOffset).
        let initial = provider();
        if let Some(slot) = crate::providers::providers_mut(&mut self.context) {
            slot.viewport = Some(provider.clone());
        }
        let mut host = host_cell(&mut self.context).expect("JavaScript host installed in context");
        host.scroll_x = initial.scroll_x;
        host.scroll_y = initial.scroll_y;
        host.viewport_provider = Some(provider);
    }

    /// Installs the History API provider (`pushState`/`replaceState`/`back`/`forward`/`go`).
    /// Without a provider those methods are a documented no-op.
    pub fn set_history_provider(&mut self, provider: crate::host::HistoryProvider) {
        if let Some(slot) = crate::providers::providers_mut(&mut self.context) {
            slot.history = Some(provider.clone());
        }
        host_cell(&mut self.context)
            .expect("JavaScript host installed in context")
            .history_provider = Some(provider);
    }

    /// Installs the `location.assign/replace/reload` provider.
    pub fn set_location_provider(&mut self, provider: crate::host::LocationProvider) {
        if let Some(slot) = crate::providers::providers_mut(&mut self.context) {
            slot.location = Some(provider.clone());
        }
        host_cell(&mut self.context)
            .expect("JavaScript host installed in context")
            .location_provider = Some(provider);
    }

    /// Installs optional Web Storage persistence and loads the current snapshots.
    pub fn set_storage_provider(&mut self, provider: StorageProvider) {
        let local = (provider.load)(StorageKind::Local);
        let session = (provider.load)(StorageKind::Session);
        if let Some(slot) = crate::providers::providers_mut(&mut self.context) {
            slot.storage_load = Some(provider.load.clone());
            slot.storage_save = Some(provider.save.clone());
        }
        let mut host = host_cell(&mut self.context).expect("JavaScript host installed in context");
        host.local_storage = local.into_iter().collect();
        host.session_storage = session.into_iter().collect();
        host.storage_provider = Some(provider);
    }

    /// Installs the host cookie jar provider used by `document.cookie`.
    pub fn set_cookie_provider(&mut self, provider: crate::host::CookieProvider) {
        if let Some(slot) = crate::providers::providers_mut(&mut self.context) {
            slot.cookie_get = Some(provider.get.clone());
            slot.cookie_set = Some(provider.set.clone());
        }
        host_cell(&mut self.context)
            .expect("JavaScript host installed in context")
            .cookie_provider = Some(provider);
    }

    /// Installs the provider behind `document.fonts` (CSS Font Loading §3–§4).
    ///
    /// `declared` reports the document's `@font-face` rules in document order — those become
    /// the CSS-connected `FontFace`s of the set — and `available` answers whether the engine
    /// can resolve a family without a swap, which is what `check()` and `FontFace.load()`
    /// report. Without a provider the set is empty and nothing is resolvable, which is the
    /// honest answer: `document.fonts.ready` still fulfils.
    pub fn set_font_provider(&mut self, provider: crate::providers::FontProvider) {
        let slot = crate::providers::providers_mut(&mut self.context)
            .expect("provider slot installed while building the realm");
        slot.font = Some(provider);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn document(html: &str) -> Document {
        megi_html::parse_document(html, false)
    }

    /// The id table is built in the same document walk that knows each `NodeId`:
    /// duplicate ids keep the first element in document order (like getElementById)
    /// and the handle maps back to that exact node.
    #[test]
    fn id_wrappers_map_each_unique_id_to_its_first_element() {
        let doc = document(
            "<!doctype html><body><div id='a'></div><div id='b'></div><div id='a'></div></body>",
        );
        let first_a = doc.get_element_by_id("a").expect("first #a");
        let runtime = JsRuntime::with_document(doc, "about:blank".to_owned()).expect("runtime");
        let state = runtime
            .native_state
            .as_ref()
            .expect("native state")
            .lock()
            .expect("native state lock");
        let ids: Vec<&str> = state.id_objects.iter().map(|(id, _)| id.as_str()).collect();
        assert_eq!(ids, ["a", "b"], "duplicate ids keep only the first element");
        let handle_a = state.id_objects[0].1;
        assert!(
            state.node_objects.contains(&(handle_a, first_a)),
            "the handle for #a maps to the first element with that id"
        );
    }
}
