//! Tests for `ArrayBuffer`/`TypedArray`, Web APIs (`localStorage`, `sessionStorage`,
//! `location`, `atob`/`btoa`, `classList`, `style`, `document.write`), and Boa-free
//! `megi_js::JsRuntime` (`--no-default-features --features native-vm`).

use megi_js::vm::{DomRuntime, Value, Vm};

#[test]
fn typed_arrays_and_array_buffer() {
    let mut vm = Vm::new();
    let res = vm
        .eval(
            r#"
            let buf = new ArrayBuffer(8);
            let u8 = new Uint8Array([10, 20, 30, 40]);
            let clamped = new Uint8ClampedArray([-5, 128, 999]);
            let i32 = new Int32Array(buf);
            i32[0] = -42;
            i32[1] = 123456;
            let f64 = new Float64Array([1.5, 2.5]);
            let sub = u8.subarray(1, 3);
            let sl = u8.slice(2);
            let dst = new Uint8Array(4);
            dst.set([7, 8], 1);
            [
                buf.byteLength,
                u8.length,
                clamped[0],
                clamped[1],
                clamped[2],
                i32[0],
                i32[1],
                f64[0] + f64[1],
                sub[0],
                sub[1],
                sl[0],
                dst[1],
                dst[2],
            ].join(",");
            "#,
        )
        .expect("typed arrays");
    assert_eq!(
        res.format(&vm.heap),
        "8,4,0,128,255,-42,123456,4,20,30,30,7,8"
    );
}

#[test]
fn typed_array_int32_reads_and_writes_correctly() {
    let mut vm = Vm::new();
    let v = vm
        .eval("let a = new Int32Array(2); a[0] = 100000; a[1] = -250000; a[0] + a[1];")
        .expect("i32");
    assert_eq!(v, Value::Int(-150000));
}

#[test]
fn dom_runtime_web_apis_storage_location_base64_classlist_style_and_write() {
    let doc = megi_html::parse_document(
        "<html><body><div id='card' class='a b'>hi</div></body></html>",
        false,
    );
    let mut rt = DomRuntime::new(doc, "https://app.megi.dev/watch?v=1#top");
    let out = rt
        .eval(
            r#"
            localStorage.setItem("theme", "dark");
            sessionStorage.setItem("tab", "42");
            let st = localStorage.getItem("theme") + ":" + localStorage.length + ":" + sessionStorage.getItem("tab");
            let encoded = btoa("MegiVM!");
            let decoded = atob(encoded);
            let loc = location.origin + "|" + location.pathname + "|" + location.search + "|" + location.hash;

            let card = document.getElementById("card");
            card.classList.add("active");
            card.classList.remove("a");
            let hasB = card.classList.contains("b");
            let toggled = card.classList.toggle("open");
            card.style.setProperty("color", "red");
            card.style.setProperty("display", "flex");
            card.style.removeProperty("display");
            document.write("<p id='written'>ok</p>");
            let wText = document.getElementById("written").textContent;
            [
                st,
                encoded,
                decoded,
                loc,
                card.className,
                hasB,
                toggled,
                card.classList.length,
                card.style.getPropertyValue("color"),
                card.style.cssText,
                wText,
            ].join(";");
            "#,
        )
        .expect("web apis");
    assert_eq!(
        out,
        "dark:1:42;TWVnaVZNIQ==;MegiVM!;https://app.megi.dev|/watch|?v=1|#top;b active open;true;true;3;red;color: red;ok"
    );
}

#[cfg(all(not(feature = "js"), feature = "native-vm"))]
#[test]
fn boa_free_js_runtime_evaluates_and_mutates_dom() {
    let mut doc =
        megi_html::parse_document("<html><body><p id='msg'>init</p></body></html>", false);
    let out = megi_js::JsRuntime::eval_on_document(
        &mut doc,
        r#"
        class Greeter {
            constructor(name) { this.name = name; }
            greet() { return `Hello ${this.name}`; }
        }
        let p = document.getElementById("msg");
        p.textContent = new Greeter("NoBoa").greet();
        p.classList.add("ready");
        p.textContent;
        "#,
        "https://megi.local/",
    )
    .expect("eval_on_document without boa");
    assert_eq!(out, "Hello NoBoa");
    let el = doc.get_element_by_id("msg").expect("msg");
    assert_eq!(doc.text_content(el), "Hello NoBoa");
}
