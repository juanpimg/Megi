use megi_js::runtime::JsRuntime;

#[test]
fn debug_all_canvas() {
    let snippets: &[(&str, &str)] = &[
        (
            "var c = document.createElement('canvas'); c.width = 100; c.height = 100; var ctx = c.getContext('2d'); ctx.fillStyle = '#ff0000'; ctx.beginPath(); ctx.arc(50, 50, 20, 0, Math.PI); ctx.fill(); var lower = ctx.getImageData(50, 60, 1, 1).data; var upper = ctx.getImageData(50, 40, 1, 1).data; [lower[0], lower[1], lower[2], lower[3], upper[0], upper[1], upper[2], upper[3]].join(',');",
            "arc",
        ),
        (
            "var c = document.createElement('canvas'); c.width = 100; c.height = 60; var ctx = c.getContext('2d'); ctx.strokeStyle = '#ff0000'; ctx.lineWidth = 3; ctx.beginPath(); ctx.moveTo(10, 50); ctx.bezierCurveTo(30, 10, 70, 10, 90, 50); ctx.stroke(); var apex = ctx.getImageData(50, 20, 1, 1).data; [apex[0], apex[3]].join(',');",
            "bezier",
        ),
        (
            "var c = document.createElement('canvas'); c.width = 100; c.height = 100; var ctx = c.getContext('2d'); ctx.drawImage(c, 0, 0); var d = ctx.getImageData(0, 0, 1, 1).data; d.join(',');",
            "drawimage",
        ),
        (
            "var c = document.createElement('canvas'); c.width = 100; c.height = 100; var ctx = c.getContext('2d'); ctx.save(); ctx.translate(10, 10); ctx.fillRect(0, 0, 5, 5); ctx.restore(); var d = ctx.getImageData(10, 10, 1, 1).data; d.join(',');",
            "transform",
        ),
        (
            "var c = document.createElement('canvas'); c.width = 100; c.height = 100; var ctx = c.getContext('2d'); var g = ctx.createLinearGradient(0, 0, 100, 0); g.addColorStop(0, 'red'); g.addColorStop(1, 'blue'); ctx.fillStyle = g; ctx.fillRect(0, 0, 100, 100); var d = ctx.getImageData(50, 50, 1, 1).data; d.join(',');",
            "gradient",
        ),
        (
            "var c = document.createElement('canvas'); c.width = 100; c.height = 100; var ctx = c.getContext('2d'); var g = ctx.createRadialGradient(50, 50, 0, 50, 50, 50); g.addColorStop(0, 'red'); g.addColorStop(1, 'blue'); ctx.fillStyle = g; ctx.fillRect(0, 0, 100, 100); var d = ctx.getImageData(50, 50, 1, 1).data; d.join(',');",
            "radial",
        ),
    ];
    for (i, (code, name)) in snippets.iter().enumerate() {
        let mut rt = JsRuntime::new().expect("runtime");
        match rt.eval(code, name) {
            Ok(out) => println!("TEST_{i}_{name}_OK: {out}"),
            Err(e) => println!("TEST_{i}_{name}_ERR: {e:?}"),
        }
    }
}
