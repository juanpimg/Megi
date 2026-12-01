use super::*;

// ---------------------------------------------------------------------------
// IntersectionObserver geometry and delivery (W3C Intersection Observer §2-§3)
// ---------------------------------------------------------------------------
//
// Split from `intersection.rs` to keep both files inside the architecture line cap.
// Every rectangle comes from the same layout provider that backs
// `getBoundingClientRect` (`geometry::node_rect`), so an entry always reports the
// geometry the paint stage will use for that node.

/// Expands `rootRect` by the parsed margins.
///
/// W3C Intersection Observer §2.2: "Percentages are resolved relative to the width of
/// the undilated rectangle", for all four sides.
fn inflate_root(rect: (f64, f64, f64, f64), margin: IntersectionMargin) -> (f64, f64, f64, f64) {
    let (x, y, width, height) = rect;
    let top = margin.top.resolve(width);
    let bottom = margin.bottom.resolve(width);
    let left = margin.left.resolve(width);
    let right = margin.right.resolve(width);
    (
        x - left,
        y - top,
        width + left + right,
        height + top + bottom,
    )
}

/// Clips `target` against `root`; negative sizes mean the rectangles are disjoint.
fn clip(target: (f64, f64, f64, f64), root: (f64, f64, f64, f64)) -> (f64, f64, f64, f64) {
    let left = target.0.max(root.0);
    let top = target.1.max(root.1);
    let right = (target.0 + target.2).min(root.0 + root.2);
    let bottom = (target.1 + target.3).min(root.1 + root.3);
    (left, top, right - left, bottom - top)
}

/// §3.2: is the ratio crossing one of the observer's thresholds?
fn threshold_crossed(thresholds: &[f64], previous: f64, current: f64) -> bool {
    if (previous - current).abs() < f64::EPSILON {
        return false;
    }
    let (low, high) = if previous < current {
        (previous, current)
    } else {
        (current, previous)
    };
    thresholds
        .iter()
        .any(|threshold| *threshold >= low && *threshold < high)
}

/// The parts of one registration the delivery pass needs outside the host borrow.
struct ObserverPlan {
    object_slot: u32,
    root: Option<NodeId>,
    margin: IntersectionMargin,
    thresholds: Vec<f64>,
    targets: Vec<IntersectionTarget>,
}

fn plan_observer(context: &mut Context, slot: u32) -> Option<ObserverPlan> {
    with_context_host(context, |host| {
        host.intersection_observers
            .iter()
            .find(|registration| registration.object_slot == slot)
            .map(|registration| ObserverPlan {
                object_slot: registration.object_slot,
                root: registration.root,
                margin: registration.margin,
                thresholds: registration.thresholds.clone(),
                targets: registration.targets.clone(),
            })
    })
    .flatten()
}

/// Computes and records the entries the next delivery must report for `slot`.
pub(crate) fn compute_entries(
    context: &mut Context,
    slot: u32,
) -> JsResult<Vec<IntersectionEntry>> {
    let Some(plan) = plan_observer(context, slot) else {
        return Ok(Vec::new());
    };
    let (viewport_width, viewport_height) = viewport_size(context);
    let root_rect = match plan.root {
        None => Some((0.0, 0.0, viewport_width, viewport_height)),
        Some(root) => {
            let attached =
                with_context_host(context, |host| host.document.try_node(root).is_some())
                    .unwrap_or(false);
            if attached {
                node_rect(context, root).map(|rect| rect_from_border(&rect))
            } else {
                None
            }
        }
    };
    // §2.3: `rootBounds` is the root intersection rectangle, i.e. the root box already
    // expanded by `rootMargin`; the same rectangle clips every target.
    let root_bounds = root_rect.map(|rect| inflate_root(rect, plan.margin));
    let time = with_context_host(context, |host| host.now_ms()).unwrap_or(0) as f64;
    let mut entries = Vec::new();
    let mut kept = Vec::new();
    for target in &plan.targets {
        let attached = with_context_host(context, |host| {
            host.document.try_node(target.node).is_some()
        })
        .unwrap_or(false);
        if !attached {
            // §2.3: a removed target is unobserved.
            continue;
        }
        let bounding = node_rect(context, target.node)
            .map(|rect| rect_from_border(&rect))
            .unwrap_or((0.0, 0.0, 0.0, 0.0));
        let (is_intersecting, ratio, intersection) = match root_bounds {
            Some(root) => {
                let clipped = clip(bounding, root);
                let intersecting = clipped.2 >= 0.0 && clipped.3 >= 0.0;
                let area = bounding.2.max(0.0) * bounding.3.max(0.0);
                let overlap = clipped.2.max(0.0) * clipped.3.max(0.0);
                let ratio = if area <= 0.0 {
                    if intersecting { 1.0 } else { 0.0 }
                } else {
                    (overlap / area).clamp(0.0, 1.0)
                };
                (
                    intersecting,
                    ratio,
                    (clipped.0, clipped.1, clipped.2.max(0.0), clipped.3.max(0.0)),
                )
            }
            None => (false, 0.0, (0.0, 0.0, 0.0, 0.0)),
        };
        let notify = !target.notified
            || is_intersecting != target.last_intersecting
            || threshold_crossed(&plan.thresholds, target.last_ratio, ratio);
        kept.push(IntersectionTarget {
            node: target.node,
            notified: true,
            last_ratio: ratio,
            last_intersecting: is_intersecting,
        });
        if notify {
            entries.push(IntersectionEntry {
                node: target.node,
                is_intersecting,
                ratio,
                bounding_rect: bounding,
                intersection_rect: intersection,
                root_bounds,
                time,
            });
        }
    }
    if !kept.is_empty() || !plan.targets.is_empty() {
        with_context_host(context, |host| {
            if let Some(registration) = host
                .intersection_observers
                .iter_mut()
                .find(|registration| registration.object_slot == plan.object_slot)
            {
                registration.targets = kept;
            }
        });
    }
    Ok(entries)
}

pub(super) fn entries_array(
    context: &mut Context,
    entries: &[IntersectionEntry],
) -> JsResult<JsArray> {
    let array = JsArray::from_iter([], context);
    for (index, entry) in entries.iter().enumerate() {
        let target = wrap_node(context, entry.node)?;
        let bounding = rect_object(entry.bounding_rect, context);
        let intersection = rect_object(entry.intersection_rect, context);
        let root_bounds = match entry.root_bounds {
            Some(rect) => rect_object(rect, context),
            None => JsValue::null(),
        };
        let mut init = ObjectInitializer::new(context);
        init.property(js_string!("target"), target, Attribute::READONLY);
        init.property(
            js_string!("isIntersecting"),
            JsValue::from(entry.is_intersecting),
            Attribute::READONLY,
        );
        init.property(
            js_string!("intersectionRatio"),
            JsValue::from(entry.ratio),
            Attribute::READONLY,
        );
        init.property(
            js_string!("intersectionRect"),
            intersection,
            Attribute::READONLY,
        );
        init.property(
            js_string!("boundingClientRect"),
            bounding,
            Attribute::READONLY,
        );
        init.property(js_string!("rootBounds"), root_bounds, Attribute::READONLY);
        init.property(
            js_string!("time"),
            JsValue::from(entry.time),
            Attribute::READONLY,
        );
        let record = init.build();
        array
            .set(
                js_string!(index.to_string()),
                JsValue::from(record),
                false,
                context,
            )
            .map_err(|error| js_error(error.to_string()))?;
    }
    Ok(array)
}

/// Delivers `IntersectionObserverEntry` batches at the microtask checkpoint.
pub(crate) fn deliver_intersection_entries(context: &mut Context) -> Result<(), JsError> {
    let slots: Vec<(u32, u32)> = with_context_host(context, |host| {
        host.intersection_observers
            .iter()
            .filter(|registration| !registration.targets.is_empty())
            .map(|registration| (registration.object_slot, registration.callback_slot))
            .collect()
    })
    .unwrap_or_default();
    for (object_slot, callback_slot) in slots {
        let entries = compute_entries(context, object_slot)
            .map_err(|error| JsError::Runtime(error.to_string()))?;
        if entries.is_empty() {
            continue;
        }
        let array = entries_array(context, &entries)
            .map_err(|error| JsError::Runtime(error.to_string()))?;
        let callback = root_get(context, "__megi_io_callbacks", u64::from(callback_slot))
            .map_err(|error| JsError::Runtime(error.to_string()))?;
        let object = root_get(context, "__megi_io_objects", u64::from(object_slot))
            .map_err(|error| JsError::Runtime(error.to_string()))?;
        let Some(callback) = callback.as_object() else {
            continue;
        };
        let args = [JsValue::from(array), object];
        if let Err(error) = callback.call(&JsValue::undefined(), &args, context) {
            let message = error.to_string();
            let typed = JsError::classify(&message);
            if matches!(typed, JsError::Budget(_)) {
                return Err(typed);
            }
            // A throwing callback must be reported without starving the other observers.
            crate::events::report_uncaught(context, &message, "<intersection-observer>")?;
        }
    }
    Ok(())
}
