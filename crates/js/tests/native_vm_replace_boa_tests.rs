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
fn subarray_shares_storage_with_parent() {
    // ECMA-262 §23.2.3.24 (TypedArray.prototype.subarray): the result is a
    // view over the same ArrayBuffer; writes through either alias are
    // visible in the other. `slice` (§23.2.3.22) copies instead.
    let mut vm = Vm::new();
    let res = vm
        .eval(
            r#"
            let parent = new Uint8Array([10, 20, 30, 40]);
            let sub = parent.subarray(1, 3);
            sub[0] = 99;
            let via_child = parent[1];
            parent[2] = 77;
            let via_parent = sub[1];
            let nested = sub.subarray(1);
            nested[0] = 55;
            let via_nested = sub[1] + ":" + parent[2];
            let copied = parent.slice(1, 3);
            copied[0] = 1;
            let slice_isolated = parent[1];
            let buf = new ArrayBuffer(4);
            let view = new Uint8Array(buf, 2, 2);
            view[0] = 42;
            let buf_view = new Uint8Array(buf);
            let via_buffer = buf_view[2];
            [
                via_child, via_parent, via_nested, slice_isolated,
                sub.buffer === parent.buffer, sub.byteOffset, view.byteOffset,
                sub.length, parent.length, via_buffer,
            ].join(",");
            "#,
        )
        .expect("subarray sharing");
    assert_eq!(res.format(&vm.heap), "99,77,55:55,99,true,1,2,2,4,42");
}

#[test]
fn lone_surrogate_error_and_base64_paths() {
    // Error messages keep lone surrogates (units end-to-end); btoa still
    // rejects code units > 0xFF with InvalidCharacterError.
    let doc = megi_html::parse_document("<html><body></body></html>", false);
    let mut rt = DomRuntime::new(doc, "https://x.test/");
    let out = rt
        .eval(
            r#"
            var e = new Error("\uD834");
            var caught = "";
            try { btoa("\uD834"); } catch (err) { caught = err.name; }
            [
                e.message.charCodeAt(0),
                e.toString().charCodeAt(7),
                caught,
                btoa("\u00FF"),
                atob("/w==") === "\u00FF",
            ].join(",");
            "#,
        )
        .expect("error/base64 lone surrogates");
    assert_eq!(out, "55348,55348,InvalidCharacterError,/w==,true");
}

#[test]
fn lone_surrogate_dom_text_and_attributes_round_trip() {
    // megi-core Document stores text/attribute values as WTF-16 units:
    // a lone surrogate survives createTextNode/textContent/setAttribute.
    let doc = megi_html::parse_document("<html><body></body></html>", false);
    let mut rt = DomRuntime::new(doc, "https://x.test/");
    let out = rt
        .eval(
            r#"
            var t = document.createTextNode("\uD834");
            var el = document.createElement("div");
            el.textContent = "\uD834x";
            el.setAttribute("data-x", "\uD834");
            [
                t.data.length,
                t.data.charCodeAt(0),
                el.textContent.length,
                el.textContent.charCodeAt(0),
                el.getAttribute("data-x").charCodeAt(0),
            ].join(",");
            "#,
        )
        .expect("dom lone surrogates");
    assert_eq!(out, "1,55348,2,55348,55348");
}

#[test]
fn lone_surrogate_comment_pi_and_innerhtml_round_trip() {
    // Comment/PI data and HTML serialization carry WTF-16 units:
    // lone halves survive createComment, data setters, PI data and
    // innerHTML serialization of JS-created text nodes.
    let doc = megi_html::parse_document("<html><body></body></html>", false);
    let mut rt = DomRuntime::new(doc, "https://x.test/");
    let out = rt
        .eval(
            r#"
            var c = document.createComment("\uD834");
            var before = c.data.charCodeAt(0);
            c.data = "\uDD1E";
            var pi = document.createProcessingInstruction("pi", "\uD834");
            var host = document.createElement("div");
            host.appendChild(document.createTextNode("\uD834"));
            [
                c.data.length,
                before,
                c.data.charCodeAt(0),
                pi.data.charCodeAt(0),
                pi.target,
                document.createTextNode("x").target === undefined,
                host.innerHTML.length,
                host.innerHTML.charCodeAt(0),
            ].join(",");
            "#,
        )
        .expect("comment/pi/innerhtml lone surrogates");
    assert_eq!(out, "1,55348,56606,55348,pi,true,1,55348");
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
        "dark:1:42;TWVnaVZNIQ==;MegiVM!;https://app.megi.dev|/watch|?v=1|#top;b active open;true;true;3;red;color: red;;ok"
    );
}

#[cfg(all(not(feature = "js"), feature = "native-vm"))]
#[test]
fn boa_free_js_runtime_evaluates_and_mutates_dom() {
    let mut doc =
        megi_html::parse_document("<html><body><p id='msg'>init</p></body></html>", false);
    megi_js::JsRuntime::eval_on_document(
        &mut doc,
        r#"
        class Greeter {
            constructor(name) { this.name = name; }
            greet() { return `Hello ${this.name}`; }
        }
        let p = document.getElementById("msg");
        p.textContent = new Greeter("NoBoa").greet();
        p.classList.add("ready");
        "#,
        "https://megi.local/",
        &megi_js::Budget::SMALL,
    )
    .expect("eval_on_document without boa");
    let el = doc.get_element_by_id("msg").expect("msg");
    assert_eq!(doc.text_content(el), "Hello NoBoa");
}
