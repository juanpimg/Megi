//! M4#6: W3C WebAssembly Core 1.0 MVP binary interpreter and `WebAssembly.*` JS API.
//!
//! Spec: W3C WebAssembly Core 1.0 (binary format §5, execution §4) and
//! W3C WebAssembly JavaScript Interface §3-§4.

#![cfg(all(feature = "js", feature = "boa-tests"))]

use megi_js::runtime::JsRuntime;

fn runtime() -> JsRuntime {
    JsRuntime::new().expect("runtime")
}

fn push_u32_leb(out: &mut Vec<u8>, mut value: u32) {
    loop {
        let mut byte = (value & 0x7f) as u8;
        value >>= 7;
        if value != 0 {
            byte |= 0x80;
        }
        out.push(byte);
        if value == 0 {
            break;
        }
    }
}

fn push_i32_leb(out: &mut Vec<u8>, mut value: i32) {
    loop {
        let byte = (value & 0x7f) as u8;
        value >>= 7;
        let done = (value == 0 && (byte & 0x40) == 0) || (value == -1 && (byte & 0x40) != 0);
        out.push(if done { byte } else { byte | 0x80 });
        if done {
            break;
        }
    }
}

fn push_str(out: &mut Vec<u8>, text: &str) {
    push_u32_leb(out, text.len() as u32);
    out.extend_from_slice(text.as_bytes());
}

fn push_section(out: &mut Vec<u8>, id: u8, payload: &[u8]) {
    out.push(id);
    push_u32_leb(out, payload.len() as u32);
    out.extend_from_slice(payload);
}

fn wasm_header() -> Vec<u8> {
    vec![0x00, 0x61, 0x73, 0x6d, 0x01, 0x00, 0x00, 0x00]
}

fn to_js_byte_array(bytes: &[u8]) -> String {
    let items: Vec<String> = bytes.iter().map(|b| format!("0x{b:02x}")).collect();
    format!("new Uint8Array([{}])", items.join(","))
}

fn answer_module_bytes() -> Vec<u8> {
    let mut m = wasm_header();
    // Type: () -> i32
    push_section(&mut m, 1, &[1, 0x60, 0, 1, 0x7f]);
    // Function: [type 0]
    push_section(&mut m, 3, &[1, 0]);
    // Export: "answer" -> func 0
    let mut exp = vec![1];
    push_str(&mut exp, "answer");
    exp.extend_from_slice(&[0x00, 0x00]);
    push_section(&mut m, 7, &exp);
    // Code: locals=0, i32.const 42, end
    let mut body = vec![0x00, 0x41];
    push_i32_leb(&mut body, 42);
    body.push(0x0b);
    let mut code = vec![1];
    push_u32_leb(&mut code, body.len() as u32);
    code.extend_from_slice(&body);
    push_section(&mut m, 10, &code);
    m
}

fn add_and_fib_bytes() -> Vec<u8> {
    let mut m = wasm_header();
    // Type 0: (i32, i32) -> i32; Type 1: (i32) -> i32
    push_section(
        &mut m,
        1,
        &[2, 0x60, 2, 0x7f, 0x7f, 1, 0x7f, 0x60, 1, 0x7f, 1, 0x7f],
    );
    // Func 0 -> type 0, Func 1 -> type 1
    push_section(&mut m, 3, &[2, 0, 1]);
    let mut exp = vec![2];
    push_str(&mut exp, "add");
    exp.extend_from_slice(&[0x00, 0x00]);
    push_str(&mut exp, "fib");
    exp.extend_from_slice(&[0x00, 0x01]);
    push_section(&mut m, 7, &exp);

    let body_add = vec![0x00, 0x20, 0x00, 0x20, 0x01, 0x6a, 0x0b];
    // if (n < 2) n else fib(n-1) + fib(n-2)
    let body_fib = vec![
        0x00, 0x20, 0x00, 0x41, 0x02, 0x48, // local.get 0; i32.const 2; i32.lt_s
        0x04, 0x7f, // if (result i32)
        0x20, 0x00, // local.get 0
        0x05, // else
        0x20, 0x00, 0x41, 0x01, 0x6b, 0x10, 0x01, // fib(n - 1)
        0x20, 0x00, 0x41, 0x02, 0x6b, 0x10, 0x01, // fib(n - 2)
        0x6a, // i32.add
        0x0b, // end if
        0x0b, // end func
    ];
    let mut code = vec![2];
    for body in [&body_add, &body_fib] {
        push_u32_leb(&mut code, body.len() as u32);
        code.extend_from_slice(body);
    }
    push_section(&mut m, 10, &code);
    m
}

fn memory_module_bytes() -> Vec<u8> {
    let mut m = wasm_header();
    // Type 0: (i32) -> i32; Type 1: (i32, i32) -> ()
    push_section(
        &mut m,
        1,
        &[2, 0x60, 1, 0x7f, 1, 0x7f, 0x60, 2, 0x7f, 0x7f, 0],
    );
    // Func 0: sum4 (t0), Func 1: store_u32 (t1), Func 2: grow (t0)
    push_section(&mut m, 3, &[3, 0, 1, 0]);
    // Memory: min 1, max 4
    push_section(&mut m, 5, &[1, 0x01, 1, 4]);
    let mut exp = vec![4];
    push_str(&mut exp, "memory");
    exp.extend_from_slice(&[0x02, 0x00]);
    push_str(&mut exp, "sum4");
    exp.extend_from_slice(&[0x00, 0x00]);
    push_str(&mut exp, "store_u32");
    exp.extend_from_slice(&[0x00, 0x01]);
    push_str(&mut exp, "grow");
    exp.extend_from_slice(&[0x00, 0x02]);
    push_section(&mut m, 7, &exp);

    let sum4 = vec![
        0x00, // locals
        0x20, 0x00, 0x2d, 0x00, 0x00, // i32.load8_u offset=0
        0x20, 0x00, 0x2d, 0x00, 0x01, 0x6a, // + byte[1]
        0x20, 0x00, 0x2d, 0x00, 0x02, 0x6a, // + byte[2]
        0x20, 0x00, 0x2d, 0x00, 0x03, 0x6a, // + byte[3]
        0x0b,
    ];
    let store_u32 = vec![0x00, 0x20, 0x00, 0x20, 0x01, 0x36, 0x02, 0x00, 0x0b];
    let grow = vec![0x00, 0x20, 0x00, 0x40, 0x00, 0x0b];
    let mut code = vec![3];
    for body in [&sum4, &store_u32, &grow] {
        push_u32_leb(&mut code, body.len() as u32);
        code.extend_from_slice(body);
    }
    push_section(&mut m, 10, &code);
    // Data: 1 segment in mem 0 at offset 0: "Megi"
    let mut data = vec![1, 0x00, 0x41, 0x00, 0x0b];
    push_str(&mut data, "Megi");
    push_section(&mut m, 11, &data);
    m
}

fn import_and_start_bytes() -> Vec<u8> {
    let mut m = wasm_header();
    // Type 0: (i32) -> i32; Type 1: () -> (); Type 2: () -> i32
    push_section(
        &mut m,
        1,
        &[3, 0x60, 1, 0x7f, 1, 0x7f, 0x60, 0, 0, 0x60, 0, 1, 0x7f],
    );
    let mut imp = vec![1];
    push_str(&mut imp, "env");
    push_str(&mut imp, "scale");
    imp.extend_from_slice(&[0x00, 0x00]); // func type 0 => func idx 0
    push_section(&mut m, 2, &imp);
    // Local Func 1 -> type 1 (start), Func 2 -> type 2 (compute)
    push_section(&mut m, 3, &[2, 1, 2]);
    // Global 0: mutable i32 init 5
    push_section(&mut m, 6, &[1, 0x7f, 0x01, 0x41, 0x05, 0x0b]);
    let mut exp = vec![1];
    push_str(&mut exp, "compute");
    exp.extend_from_slice(&[0x00, 0x02]);
    push_section(&mut m, 7, &exp);
    // Start section: func 1
    push_section(&mut m, 8, &[1]);
    let start_fn = vec![0x00, 0x41, 0x0a, 0x24, 0x00, 0x0b]; // global 0 = 10
    let compute_fn = vec![0x00, 0x23, 0x00, 0x10, 0x00, 0x0b]; // call env.scale(global 0)
    let mut code = vec![2];
    for body in [&start_fn, &compute_fn] {
        push_u32_leb(&mut code, body.len() as u32);
        code.extend_from_slice(body);
    }
    push_section(&mut m, 10, &code);
    m
}

fn trap_module_bytes() -> Vec<u8> {
    let mut m = wasm_header();
    push_section(&mut m, 1, &[2, 0x60, 1, 0x7f, 1, 0x7f, 0x60, 0, 0]);
    push_section(&mut m, 3, &[3, 0, 1, 1]);
    let mut exp = vec![3];
    push_str(&mut exp, "divZero");
    exp.extend_from_slice(&[0x00, 0x00]);
    push_str(&mut exp, "trapUnreachable");
    exp.extend_from_slice(&[0x00, 0x01]);
    push_str(&mut exp, "spin");
    exp.extend_from_slice(&[0x00, 0x02]);
    push_section(&mut m, 7, &exp);
    let div_zero = vec![0x00, 0x41, 0x0a, 0x20, 0x00, 0x6d, 0x0b];
    let unreach = vec![0x00, 0x00, 0x0b];
    let spin = vec![0x00, 0x03, 0x40, 0x0c, 0x00, 0x0b, 0x0b];
    let mut code = vec![3];
    for body in [&div_zero, &unreach, &spin] {
        push_u32_leb(&mut code, body.len() as u32);
        code.extend_from_slice(body);
    }
    push_section(&mut m, 10, &code);
    m
}

#[test]
fn wasm_export_returns_42() {
    let mut rt = runtime();
    let bytes_js = to_js_byte_array(&answer_module_bytes());
    let script = format!(
        "var b = {bytes_js}; \
         globalThis.__valid = WebAssembly.validate(b); \
         globalThis.__ans = null; \
         WebAssembly.instantiate(b).then(function(r) {{ \
           globalThis.__isMod = r.module instanceof WebAssembly.Module; \
           globalThis.__isInst = r.instance instanceof WebAssembly.Instance; \
           globalThis.__ans = r.instance.exports.answer(); \
         }});"
    );
    rt.eval(&script, "wasm_answer").expect("eval answer");
    rt.run_microtasks().expect("drain instantiate promise");
    let out = rt
        .eval(
            "[__valid, __isMod, __isInst, __ans].join(',')",
            "wasm_answer_read",
        )
        .expect("read");
    assert_eq!(out, "true,true,true,42");
}

#[test]
fn wasm_add_and_recursive_fibonacci() {
    let mut rt = runtime();
    let bytes_js = to_js_byte_array(&add_and_fib_bytes());
    let out = rt
        .eval(
            &format!(
                "var mod = new WebAssembly.Module({bytes_js}); \
                 var inst = new WebAssembly.Instance(mod); \
                 [inst.exports.add(20, 22), inst.exports.fib(0), inst.exports.fib(1), inst.exports.fib(10)].join(',');"
            ),
            "wasm_fib",
        )
        .expect("eval fib");
    assert_eq!(out, "42,0,1,55");
}

#[test]
fn wasm_linear_memory_and_js_buffer_interop() {
    let mut rt = runtime();
    let bytes_js = to_js_byte_array(&memory_module_bytes());
    let out = rt
        .eval(
            &format!(
                "var inst = new WebAssembly.Instance(new WebAssembly.Module({bytes_js})); \
                 var mem = inst.exports.memory; \
                 var view = new Uint8Array(mem.buffer); \
                 var hello = String.fromCharCode(view[0], view[1], view[2], view[3]); \
                 var initSum = inst.exports.sum4(0); \
                 view[16] = 1; view[17] = 2; view[18] = 3; view[19] = 4; \
                 var jsWriteSum = inst.exports.sum4(16); \
                 inst.exports.store_u32(24, 0x04030201); \
                 var afterStore = new Uint8Array(mem.buffer)[24]; \
                 var prevPages = inst.exports.grow(1); \
                 var grownLen = mem.buffer.byteLength; \
                 var failGrow = mem.grow(10); \
                 [hello, initSum, jsWriteSum, afterStore, prevPages, grownLen, failGrow].join('|');"
            ),
            "wasm_mem",
        )
        .expect("eval memory");
    // 'M'(77)+'e'(101)+'g'(103)+'i'(105) = 386
    assert_eq!(out, "Megi|386|10|1|1|131072|-1");
}

#[test]
fn wasm_host_import_function_and_start_section() {
    let mut rt = runtime();
    let bytes_js = to_js_byte_array(&import_and_start_bytes());
    let out = rt
        .eval(
            &format!(
                "var calls = []; \
                 var imports = {{ env: {{ scale: function(x) {{ calls.push(x); return x * 4 + 2; }} }} }}; \
                 var inst = new WebAssembly.Instance(new WebAssembly.Module({bytes_js}), imports); \
                 [inst.exports.compute(), calls.join(',')].join('|');"
            ),
            "wasm_import_start",
        )
        .expect("eval import and start");
    assert_eq!(out, "42|10");
}

#[test]
fn wasm_errors_compile_link_and_runtime() {
    let mut rt = runtime();
    let imp_bytes = to_js_byte_array(&import_and_start_bytes());
    let trap_bytes = to_js_byte_array(&trap_module_bytes());
    let out = rt
        .eval(
            &format!(
                "function kindOf(fn) {{ \
                   try {{ fn(); return 'ok'; }} catch (e) {{ return e.name; }} \
                 }} \
                 var bad = new Uint8Array([0x00, 0x61, 0x73, 0x00, 0x01, 0, 0, 0]); \
                 var inv = WebAssembly.validate(bad); \
                 var cErr = kindOf(function() {{ new WebAssembly.Module(bad); }}); \
                 var modImp = new WebAssembly.Module({imp_bytes}); \
                 var lErr = kindOf(function() {{ new WebAssembly.Instance(modImp, {{}}); }}); \
                 var trapInst = new WebAssembly.Instance(new WebAssembly.Module({trap_bytes})); \
                 var rDiv = kindOf(function() {{ trapInst.exports.divZero(0); }}); \
                 var rUnr = kindOf(function() {{ trapInst.exports.trapUnreachable(); }}); \
                 var rSpin = kindOf(function() {{ trapInst.exports.spin(); }}); \
                 [inv, cErr, lErr, rDiv, rUnr, rSpin].join('|');"
            ),
            "wasm_errors",
        )
        .expect("eval error classification");
    assert_eq!(
        out,
        "false|CompileError|LinkError|RuntimeError|RuntimeError|RuntimeError"
    );
}

#[test]
fn wasm_module_introspection_exports_and_imports() {
    let mut rt = runtime();
    let imp_bytes = to_js_byte_array(&import_and_start_bytes());
    let mem_bytes = to_js_byte_array(&memory_module_bytes());
    let out = rt
        .eval(
            &format!(
                "var modA = new WebAssembly.Module({imp_bytes}); \
                 var imps = WebAssembly.Module.imports(modA); \
                 var expsA = WebAssembly.Module.exports(modA); \
                 var modB = new WebAssembly.Module({mem_bytes}); \
                 var expsB = WebAssembly.Module.exports(modB); \
                 [imps[0].module + '.' + imps[0].name + ':' + imps[0].kind, \
                  expsA[0].name + ':' + expsA[0].kind, \
                  expsB.map(function(e) {{ return e.name + ':' + e.kind; }}).join(',')].join('|');"
            ),
            "wasm_introspection",
        )
        .expect("eval introspection");
    assert_eq!(
        out,
        "env.scale:function|compute:function|memory:memory,sum4:function,store_u32:function,grow:function"
    );
}
