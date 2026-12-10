//! Canvas 2D context prototype, drawing operations and `getImageData`.
//!
//! Split from `dom_net_canvas.rs`/`dom_providers.rs` (AGENTS.md §4).

#[cfg(any(feature = "js", feature = "native-vm"))]
use std::sync::PoisonError;
use std::sync::{Arc, Mutex};

use super::Vm;
#[cfg_attr(not(any(feature = "js", feature = "native-vm")), allow(unused_imports))]
use super::dom_host_state::{NativeHostState, node_from, prop_by_name};
use super::dom_interfaces::throw_named;
use super::heap::Heap;
use super::value::{ObjId, Value};

/// Installs the shared `CanvasRenderingContext2D` prototype.
pub(super) fn install_canvas_context_proto(heap: &mut Heap) -> ObjId {
    let proto = heap.alloc_object(None);
    for (name, id) in [
        ("fillRect", 414_u16),
        ("clearRect", 415),
        ("strokeRect", 416),
        ("beginPath", 417),
        ("moveTo", 427),
        ("lineTo", 428),
        ("stroke", 429),
        ("fill", 430),
        ("closePath", 581),
        ("quadraticCurveTo", 582),
        ("bezierCurveTo", 583),
        ("rect", 584),
        ("arc", 585),
        ("save", 586),
        ("restore", 587),
        ("translate", 588),
        ("scale", 589),
        ("rotate", 590),
        ("transform", 591),
        ("setTransform", 592),
        ("resetTransform", 593),
        ("drawImage", 594),
        ("createLinearGradient", 595),
        ("createRadialGradient", 596),
        ("fillText", 598),
        ("strokeText", 599),
        ("measureText", 600),
        ("putImageData", 601),
        ("getImageData", 992),
    ] {
        let key = heap.intern(name);
        heap.set_prop(proto, key, Value::NativeFunc(id));
    }
    proto
}

/// Dispatches the canvas drawing ids.
pub(super) fn handle_canvas_op(
    id: u16,
    this_val: Value,
    args: &[Value],
    state: &Arc<Mutex<NativeHostState>>,
    heap: &mut Heap,
) -> Value {
    #[cfg(any(feature = "js", feature = "native-vm"))]
    if let (Some(nid), Value::Obj(oid)) = (node_from(this_val, heap), this_val) {
        let line_w = prop_by_name(oid, "lineWidth", heap).map_or(1.0, |v| v.to_f64(heap));
        let farg = |i: usize| args.get(i).map_or(0.0, |v| v.to_f64(heap));
        let (x, y, w, h) = (farg(0), farg(1), farg(2), farg(3));
        // Paint resolution: a CanvasGradient object carries its surface-local
        // gradient id; anything else is parsed as a CSS color string. Applied
        // before every op so `ctx.fillStyle = grad` takes effect on the next
        // draw, mirroring the Boa binding (set_paint_style).
        let paint = |name: &str, heap: &Heap| match prop_by_name(oid, name, heap) {
            Some(Value::Obj(grad)) => prop_by_name(grad, "__megi_gradient_id", heap)
                .filter(|v| v.to_f64(heap) >= 0.0)
                .map(|v| crate::canvas::PaintStyle::Gradient(v.to_f64(heap) as usize)),
            Some(other) => crate::canvas::Rgba::parse(&other.format(heap))
                .map(crate::canvas::PaintStyle::Color),
            None => None,
        };
        let fill_paint = paint("fillStyle", heap);
        let stroke_paint = paint("strokeStyle", heap);
        let alpha = prop_by_name(oid, "globalAlpha", heap).map_or(1.0, |v| v.to_f64(heap));
        let mut st = state.lock().unwrap_or_else(PoisonError::into_inner);
        // Gradient factories and addColorStop return values / act on the
        // gradient object, so they run before the generic op dispatch.
        if id == 595 || id == 596 {
            let mut created: Option<usize> = None;
            st.canvas_store.with_surface_mut(nid, |s| {
                created = if id == 595 {
                    s.create_linear_gradient(x, y, w, h)
                } else {
                    s.create_radial_gradient(x, y, w, h, farg(4), farg(5))
                };
            });
            drop(st);
            let grad = heap.alloc_object(None);
            let nk = heap.intern("__node");
            heap.set_prop(grad, nk, Value::from_f64(f64::from(nid.get())));
            let gk = heap.intern("__megi_gradient_id");
            heap.set_prop(grad, gk, Value::Int(created.map_or(-1, |i| i as i32)));
            let ak = heap.intern("addColorStop");
            heap.set_prop(grad, ak, Value::NativeFunc(597));
            return Value::Obj(grad);
        }
        if id == 597 {
            let offset = farg(0);
            let color = args.get(1).map_or_else(String::new, |v| v.format(heap));
            let gid =
                prop_by_name(oid, "__megi_gradient_id", heap).map_or(-1.0, |v| v.to_f64(heap));
            if gid >= 0.0
                && let Some(rgba) = crate::canvas::Rgba::parse(&color)
            {
                st.canvas_store.with_surface_mut(nid, |s| {
                    s.add_gradient_stop(gid as usize, offset, rgba);
                });
            }
            return Value::Undefined;
        }
        if id == 594 {
            // drawImage(source, ...) in its 3/5/9-arg forms.
            if let Some(src_nid) = args.first().and_then(|v| node_from(*v, heap))
                && let Some(src_surface) = st.canvas_store.snapshot_surface(src_nid)
            {
                let (sw, sh, dw, dh, dx, dy, sx, sy);
                match args.len() {
                    3 => {
                        sx = 0.0;
                        sy = 0.0;
                        sw = f64::from(src_surface.width);
                        sh = f64::from(src_surface.height);
                        dx = farg(1);
                        dy = farg(2);
                        dw = sw;
                        dh = sh;
                    }
                    5 => {
                        sx = 0.0;
                        sy = 0.0;
                        sw = f64::from(src_surface.width);
                        sh = f64::from(src_surface.height);
                        dx = farg(1);
                        dy = farg(2);
                        dw = farg(3);
                        dh = farg(4);
                    }
                    _ => {
                        sx = farg(1);
                        sy = farg(2);
                        sw = farg(3);
                        sh = farg(4);
                        dx = farg(5);
                        dy = farg(6);
                        dw = farg(7);
                        dh = farg(8);
                    }
                }
                if alpha.is_finite() {
                    st.canvas_store.with_surface_mut(nid, |s| {
                        s.global_alpha = alpha.clamp(0.0, 1.0) as f32;
                        s.draw_surface(&src_surface, sx, sy, sw, sh, dx, dy, dw, dh);
                    });
                }
            }
            return Value::Undefined;
        }
        if id == 600 {
            drop(st);
            let text = args.first().map_or_else(String::new, |v| v.format(heap));
            let obj = heap.alloc_object(None);
            let wk = heap.intern("width");
            heap.set_prop(
                obj,
                wk,
                Value::from_f64(crate::canvas::CanvasSurface::measure_text(&text)),
            );
            return Value::Obj(obj);
        }
        if id == 601 {
            if let Some(Value::Obj(img)) = args.first().copied()
                && let Some(Value::Obj(data)) =
                    prop_by_name(img, "data", heap).filter(|v| matches!(v, Value::Obj(_)))
                && let Some(elements) = heap.array_elements(data)
            {
                let bytes: Vec<u8> = elements
                    .iter()
                    .map(|v| v.to_f64(heap).clamp(0.0, 255.0) as u8)
                    .collect();
                let iw = prop_by_name(img, "width", heap).map_or(0.0, |v| v.to_f64(heap)) as u32;
                let ih = prop_by_name(img, "height", heap).map_or(0.0, |v| v.to_f64(heap)) as u32;
                st.canvas_store.with_surface_mut(nid, |s| {
                    s.put_image_data(farg(1) as i64, farg(2) as i64, iw, ih, &bytes);
                });
            }
            return Value::Undefined;
        }
        st.canvas_store.with_surface_mut(nid, |s| {
            if let Some(p) = fill_paint {
                s.set_paint(true, p);
            }
            if let Some(p) = stroke_paint {
                s.set_paint(false, p);
            }
            if alpha.is_finite() {
                s.global_alpha = alpha.clamp(0.0, 1.0) as f32;
            }
            s.set_line_width(line_w);
            match id {
                414 => s.fill_rect(x, y, w, h),
                415 => s.clear_rect(x, y, w, h),
                416 => s.stroke_rect(x, y, w, h),
                417 => s.begin_path(),
                427 => s.move_to(x, y),
                428 => s.line_to(x, y),
                429 => s.stroke_path(),
                430 => s.fill_path(),
                581 => s.close_path(),
                582 => s.quadratic_curve_to(x, y, w, h),
                583 => s.bezier_curve_to(x, y, w, h, farg(4), farg(5)),
                584 => s.rect_path(x, y, w, h),
                585 => s.arc(
                    x,
                    y,
                    w,
                    h,
                    farg(4),
                    args.get(5).is_some_and(|v| v.to_bool(heap)),
                ),
                586 => s.save(),
                587 => s.restore(),
                588 => s.translate(x, y),
                589 => s.scale(x, y),
                590 => s.rotate(x),
                591 => s.concat_transform(x, y, w, h, farg(4), farg(5)),
                592 => s.set_transform(x, y, w, h, farg(4), farg(5)),
                593 => s.reset_transform(),
                598 => {
                    let text = args.first().map_or_else(String::new, |v| v.format(heap));
                    s.fill_text(farg(1), farg(2), &text);
                }
                599 => {
                    let text = args.first().map_or_else(String::new, |v| v.format(heap));
                    s.stroke_text(farg(1), farg(2), &text);
                }
                _ => {}
            }
        });
    }
    #[cfg(not(any(feature = "js", feature = "native-vm")))]
    let _ = (id, this_val, args, state, heap);
    Value::Undefined
}

/// `CanvasRenderingContext2D.getImageData(x, y, w, h)` (WHATWG HTML §4.12.5.1.3):
/// returns an `ImageData`-shaped object over the surface's RGBA pixels.
#[cfg_attr(
    not(any(feature = "js", feature = "native-vm")),
    allow(unused_mut, unused_variables)
)]
pub(super) fn get_image_data(
    this_val: Value,
    args: &[Value],
    state: &Arc<Mutex<NativeHostState>>,
    vm: &mut Vm,
) -> Value {
    let heap = &mut vm.heap;
    let Some(nid) = node_from(this_val, heap) else {
        return Value::Null;
    };
    let number =
        |index: usize, heap: &Heap| args.get(index).map_or(0.0, |value| value.to_f64(heap));
    let x = number(0, heap) as i64;
    let y = number(1, heap) as i64;
    let width = number(2, heap).max(0.0) as u32;
    let height = number(3, heap).max(0.0) as u32;
    // §4.12.5.1.3: zero size throws; areas outside the canvas are
    // transparent black, not an error.
    if width == 0 || height == 0 {
        return throw_named(vm, "IndexSizeError", "The source width or height is 0.");
    }
    let Some(byte_len) = (width as usize)
        .checked_mul(height as usize)
        .and_then(|count| count.checked_mul(4))
        .filter(|bytes| *bytes <= 1 << 29)
    else {
        return throw_named(vm, "IndexSizeError", "The image data is too large.");
    };
    // (pixels, sub-width, sub-height, offset-x, offset-y) of the overlap.
    let mut overlap: Option<(Vec<u8>, u32, u32, usize, usize)> = None;
    #[cfg(any(feature = "js", feature = "native-vm"))]
    {
        let mut st = state.lock().unwrap_or_else(PoisonError::into_inner);
        st.canvas_store.with_surface_mut(nid, |surface| {
            let ix0 = x.max(0);
            let iy0 = y.max(0);
            let ix1 = (x as i128 + width as i128).min(i64::from(surface.width) as i128) as i64;
            let iy1 = (y as i128 + height as i128).min(i64::from(surface.height) as i128) as i64;
            if ix1 > ix0 && iy1 > iy0 {
                let (iw, ih) = ((ix1 - ix0) as u32, (iy1 - iy0) as u32);
                if let Some(sub) = surface.get_image_data(ix0, iy0, iw, ih) {
                    overlap = Some((sub, iw, ih, (ix0 - x) as usize, (iy0 - y) as usize));
                }
            }
        });
    }
    let heap = &mut vm.heap;
    let mut pixels = vec![0_u8; byte_len];
    if let Some((sub, iw, ih, ox, oy)) = overlap {
        let row = iw as usize * 4;
        let stride = width as usize * 4;
        for r in 0..ih as usize {
            let dst = (oy + r) * stride + ox * 4;
            pixels[dst..dst + row].copy_from_slice(&sub[r * row..(r + 1) * row]);
        }
    }
    let data = heap.alloc_array(
        pixels
            .iter()
            .map(|byte| Value::Int(i32::from(*byte)))
            .collect(),
    );
    let object = heap.alloc_object(None);
    for (name, value) in [
        ("width", Value::Int(width as i32)),
        ("height", Value::Int(height as i32)),
        ("data", Value::Obj(data)),
    ] {
        let key = heap.intern(name);
        heap.set_prop(object, key, value);
    }
    Value::Obj(object)
}
