use megi_js::runtime::JsRuntime;

#[test]
fn debug_arc_err() {
    let mut rt = JsRuntime::new().expect("runtime");
    let result = rt.eval(
        "var c = document.createElement('canvas'); c.width = 100; c.height = 100; \
         var ctx = c.getContext('2d'); \
         ctx.fillStyle = '#ff0000'; \
         ctx.beginPath(); \
         ctx.arc(50, 50, 20, 0, Math.PI); \
         ctx.fill(); \
         var lower = ctx.getImageData(50, 60, 1, 1).data; \
         var upper = ctx.getImageData(50, 40, 1, 1).data; \
         [lower[0], lower[1], lower[2], lower[3], upper[0], upper[1], upper[2], upper[3]].join(',');",
        "arc_angles",
    );
    match result {
        Ok(out) => println!("ARC_OK: {out}"),
        Err(e) => println!("ARC_ERR: {e:?}"),
    }
}
