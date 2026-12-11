//! Tests for `Value::Accessor`, `Object.defineProperty`, and the Boa-free `DomRuntime`.
//! Runs completely without `boa_engine` (`--no-default-features`).

use megi_js::vm::DomRuntime;
use megi_js::vm::Vm;

#[test]
fn object_define_property_value_and_getter_setter() {
    let mut vm = Vm::new();
    let res = vm
        .eval(
            r#"
            let obj = { _n: 5 };
            Object.defineProperty(obj, "count", {
                get: function() { return this._n * 2; },
                set: function(v) { this._n = v; }
            });
            Object.defineProperty(obj, "label", { value: "counter" });
            let a = obj.count;
            obj.count = 21;
            let b = obj.count;

            let proto = {};
            Object.defineProperty(proto, "tripled", {
                get: function() { return this._n * 3; }
            });
            let child = Object.create(proto);
            child._n = 7;
            obj.label + ":" + a + ":" + b + ":" + child.tripled;
            "#,
        )
        .expect("defineProperty");
    assert_eq!(res.format(&vm.heap), "counter:10:42:21");
}

#[test]
fn dom_runtime_reads_and_mutates_real_properties() {
    let doc = megi_html::parse_document(
        "<html><head><title>Old</title></head><body><h1 id='h' class='a'>Hello</h1></body></html>",
        false,
    );
    let mut rt = DomRuntime::new(doc, "https://example.test/");
    let out = rt
        .eval(
            r#"
            let h = document.getElementById("h");
            let before = document.title + ":" + h.tagName + ":" + h.className + ":" + h.textContent;
            h.textContent = "Updated!";
            h.className = "b c";
            h.id = "hero";
            document.title = "New Title";
            before + "|" + document.URL + "|" + window.document.getElementById("hero").textContent;
            "#,
        )
        .expect("dom runtime eval");
    assert_eq!(out, "Old:H1:a:Hello|https://example.test/|Updated!");

    let mutated = rt.into_document();
    let el = mutated.get_element_by_id("hero").expect("renamed id");
    assert_eq!(mutated.text_content(el), "Updated!");
    assert_eq!(
        mutated
            .node(el)
            .as_element()
            .and_then(|e| e.get_attribute("class")),
        Some("b c".to_owned())
    );
}

#[test]
fn dom_runtime_inner_html_and_tree_manipulation() {
    let doc = megi_html::parse_document("<html><body><div id='box'></div></body></html>", false);
    let mut rt = DomRuntime::new(doc, "https://example.test/");
    let out = rt
        .eval(
            r#"
            let box = document.getElementById("box");
            box.innerHTML = "<span class='tag'>ok</span>";
            let span = document.querySelector(".tag");
            let p = document.createElement("p");
            let txt = document.createTextNode("extra");
            p.appendChild(txt);
            p.setAttribute("data-x", "1");
            let had = p.hasAttribute("data-x");
            p.removeAttribute("data-x");
            box.appendChild(p);
            let childCount = box.children.length;
            let sameParent = span.parentNode.id === "box";
            let nextTag = span.nextSibling.tagName;
            box.removeChild(span);
            box.innerHTML + "|" + had + "|" + p.hasAttribute("data-x") + "|" + childCount + "|" + sameParent + "|" + nextTag;
            "#,
        )
        .expect("innerHTML + tree");
    assert_eq!(out, "<p>extra</p>|true|false|2|true|P");
}

#[test]
fn dom_runtime_events_closures_and_timers() {
    let doc = megi_html::parse_document(
        "<html><body><button id='btn'>Idle</button></body></html>",
        false,
    );
    let mut rt = DomRuntime::new(doc, "https://example.test/");
    rt.eval(
        r#"
        let btn = document.getElementById("btn");
        let clicks = 0;
        btn.addEventListener("click", ev => {
            clicks++;
            btn.textContent = ev.type + ":" + clicks;
        });
        btn.dispatchEvent("click");
        setTimeout(() => {
            btn.textContent = btn.textContent + "+timer";
        }, 0);
        Promise.resolve("+async").then(suffix => {
            btn.textContent = btn.textContent + suffix;
        });
        "#,
    )
    .expect("setup");
    rt.run_timers();
    let final_text = rt
        .eval("document.getElementById('btn').textContent")
        .expect("final text");
    assert_eq!(final_text, "click:1+timer+async");
}
