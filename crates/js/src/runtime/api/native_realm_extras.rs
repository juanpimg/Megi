//! Self-contained pieces of the native realm setup, split to stay within the
//! per-file cap (AGENTS.md §4).

use megi_js_native::Value;

/// Geometry interfaces and MutationObserver record snapshots.
pub(super) fn install_geometry_and_record_objects(
    native_realm: &mut megi_js_native::Interpreter,
    native_state: &std::sync::Arc<std::sync::Mutex<crate::runtime_native_host::NativeRuntimeState>>,
) {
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
            .client_rects_lists
            .push(rect_list);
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
}

/// Event prelude plus EventTarget/Node helper methods on the pooled objects.
pub(super) fn install_native_preludes(
    native_realm: &mut megi_js_native::Interpreter,
    targets: &[u32],
    string_objects: &[u32],
) {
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
    let get_elements_by_class_name = native_realm
        .eval("__megi_getElementsByClassName", "<native-events>")
        .expect("getElementsByClassName");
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
    for &object in targets {
        for (name, function) in &event_methods {
            native_realm
                .set_property(object, name, function.clone())
                .expect("event method");
        }
        native_realm
            .set_property(object, "closest", closest.clone())
            .expect("closest method");
        native_realm
            .set_property(
                object,
                "getElementsByClassName",
                get_elements_by_class_name.clone(),
            )
            .expect("getElementsByClassName method");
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
        for object in string_objects {
            native_realm
                .set_property(*object, name, function.clone())
                .expect("classList method");
            native_realm
                .set_property(*object, "item", item.clone())
                .expect("classList item");
        }
    }
}
