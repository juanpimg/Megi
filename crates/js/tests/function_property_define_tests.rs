use megi_js::JsRuntime;

#[test]
fn object_define_property_installs_data_properties_on_functions() {
    let mut runtime = JsRuntime::new().expect("runtime");
    let value = runtime
        .eval(
            r#"function f() {}
               Object.defineProperty(f, 'init', { value: 42 });
               Object.defineProperties(f, { other: { value: 7 } });
               Object.defineProperty(f, 'tag', { get: function () { return 'T'; } });
               f.init + ':' + f.other + ':' + ('init' in f) + ':' + f.tag"#,
            "define_property_function.js",
        )
        .expect("define property on function");
    assert_eq!(value, "42:7:true:T");
}

#[test]
fn custom_element_reads_static_observed_attributes_getter() {
    let mut runtime = JsRuntime::new().expect("runtime");
    runtime
        .eval(
            r#"var seen = [];
               class Observed extends HTMLElement {
                   static get observedAttributes() { return ['data-x']; }
                   attributeChangedCallback(name) { seen.push(name); }
               }
               customElements.define('x-observed', Observed);
               var element = document.createElement('x-observed');
               document.body.appendChild(element);
               element.setAttribute('data-x', 'v');"#,
            "observed_attributes_getter.js",
        )
        .expect("custom element observed attributes");
    runtime.run_microtasks().expect("microtasks");
    let value = runtime
        .eval("seen.join(',')", "observed_attributes_seen.js")
        .expect("attributeChangedCallback result");
    assert_eq!(value, "data-x");
}
