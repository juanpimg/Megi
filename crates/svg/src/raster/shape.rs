//! Submodule of [`super`]: shape drawing and scanline fill rasterization.

use super::*;

/// Draws one shape (fill + stroke) using the coverage canvas.
pub(crate) fn draw_shape(
    canvas: &mut Canvas,
    shape: &crate::document::Shape,
    context: &PaintContext<'_>,
) -> Result<(), SvgError> {
    if shape.opacity <= 0.0 {
        return Ok(());
    }
    let viewport = context.viewport;
    let viewport_scale = (viewport.a * viewport.d - viewport.b * viewport.c)
        .abs()
        .sqrt();
    let device_points: Vec<SubPath> = shape
        .subpaths
        .iter()
        .map(|subpath| SubPath {
            points: subpath
                .points
                .iter()
                .map(|point| viewport.apply(point.0, point.1))
                .filter(|point| point.0.is_finite() && point.1.is_finite())
                .collect(),
            closed: subpath.closed,
        })
        .filter(|subpath| subpath.points.len() >= 2)
        .collect();
    if device_points.is_empty() {
        return Ok(());
    }
    if let Some(filled) = prepare_paint(
        shape.fill,
        context.gradients,
        context.patterns,
        shape.transform,
        shape.bbox,
        viewport,
    ) && shape.fill_opacity > 0.0
    {
        canvas.clear_coverage();
        fill_scanline(
            &device_points,
            shape.fill_rule,
            canvas.width,
            canvas.height,
            &mut canvas.coverage,
        );
        mark_shape_coverage(canvas, &device_points, 1.0);
        canvas.composite_paint(&filled, shape.fill_opacity * shape.opacity, context)?;
    }
    // A hostile `stroke-width` (huge but finite) would build canvas-spanning quads/discs
    // evaluated with 16 samples per pixel for every stroked shape; clamp it relative to the
    // viewport (any wider stroke already covers the canvas).
    let stroke_cap = ((canvas.width as f32).powi(2) + (canvas.height as f32).powi(2))
        .sqrt()
        .max(1.0);
    let width = (shape.stroke_width * viewport_scale).min(stroke_cap);
    if width > 0.0
        && width.is_finite()
        && shape.stroke_opacity > 0.0
        && let Some(stroked) = prepare_paint(
            shape.stroke,
            context.gradients,
            context.patterns,
            shape.transform,
            shape.bbox,
            viewport,
        )
    {
        canvas.clear_coverage();
        stamp_stroke(
            &device_points,
            StrokeStyle {
                width,
                cap: shape.linecap,
                join: shape.linejoin,
                miter_limit: shape.miter_limit,
            },
            canvas.width,
            canvas.height,
            &mut canvas.coverage,
        );
        // A miter join can reach `miter_limit` half-widths past the vertex.
        mark_shape_coverage(
            canvas,
            &device_points,
            width * 0.5 * shape.miter_limit.max(1.0) + 2.0,
        );
        canvas.composite_paint(&stroked, shape.stroke_opacity * shape.opacity, context)?;
    }
    Ok(())
}

/// Marks the coverage bounds of a shape drawn from `subpaths`, padded by `pad`
/// device pixels. Falls back to the whole canvas when a coordinate is not finite.
fn mark_shape_coverage(canvas: &mut Canvas, subpaths: &[SubPath], pad: f32) {
    let (mut min_x, mut min_y) = (f32::INFINITY, f32::INFINITY);
    let (mut max_x, mut max_y) = (f32::NEG_INFINITY, f32::NEG_INFINITY);
    for point in subpaths.iter().flat_map(|subpath| &subpath.points) {
        let (x, y) = *point;
        if !x.is_finite() || !y.is_finite() || !pad.is_finite() {
            canvas.mark_full_coverage();
            return;
        }
        min_x = min_x.min(x);
        min_y = min_y.min(y);
        max_x = max_x.max(x);
        max_y = max_y.max(y);
    }
    if min_x > max_x {
        return; // no points: nothing was drawn
    }
    let x0 = (min_x - pad).floor().max(0.0) as usize;
    let y0 = (min_y - pad).floor().max(0.0) as usize;
    let x1 = ((max_x + pad).ceil() as i64 + 1).clamp(0, canvas.width as i64) as usize;
    let y1 = ((max_y + pad).ceil() as i64 + 1).clamp(0, canvas.height as i64) as usize;
    canvas.mark_coverage(x0.min(canvas.width), y0.min(canvas.height), x1, y1);
}

/// Draws a shape into an offscreen layer, applies inherited clips/masks/filters and
/// composites the result over the destination canvas.
pub(crate) fn draw_shape_with_effects(
    canvas: &mut Canvas,
    shape: &crate::document::Shape,
    context: &PaintContext<'_>,
    document: &Document,
) -> Result<(), SvgError> {
    let mut layer = Canvas::new(canvas.width, canvas.height);
    draw_shape(&mut layer, shape, context)?;
    for clip in &shape.clip {
        apply_clip(&mut layer, document, clip, context.viewport)?;
    }
    for mask in &shape.mask {
        apply_mask(&mut layer, document, mask, context)?;
    }
    if let Some(filter) = &shape.filter
        && let Some(spec) = document.filters.get(filter.index as usize)
    {
        apply_filter(&mut layer, spec, filter, context.viewport)?;
    }
    canvas.composite_layer(&layer);
    Ok(())
}

/// Scanline fill with 4 vertical sub-rows and analytic horizontal coverage.
/// Maximum scanline work (edges × sampled rows × sub-rows) for one fill. Past it the
/// fill samples every `step`-th pixel row and replicates that row instead of dropping
/// the shape (issue #1325), so the budget still bounds CPU work from huge paths
/// (issue #627) without turning an over-budget fill, clip or mask into a no-op.
const MAX_SCANLINE_WORK: usize = 1 << 24;

/// One non-horizontal polygon edge, pre-classified for the scanline loops.
#[derive(Clone, Copy)]
struct Edge {
    x0: f32,
    y0: f32,
    x1: f32,
    y1: f32,
    direction: i32,
    /// `min(y0, y1)`: the edge contributes coverage for `y_min <= y < y_max`.
    y_min: f32,
    /// `max(y0, y1)`.
    y_max: f32,
    /// Original insertion order, used as the exact tie-break after sorting crossings by x.
    index: usize,
}

/// Builds the non-horizontal edges of every subpath in insertion order.
fn build_edges(subpaths: &[SubPath]) -> Vec<Edge> {
    let mut edges: Vec<Edge> = Vec::new();
    for subpath in subpaths {
        let points = &subpath.points;
        if points.len() < 2 {
            continue;
        }
        for index in 0..points.len() {
            let start = points[index];
            let end = points[(index + 1) % points.len()];
            if (start.1 - end.1).abs() <= f32::EPSILON {
                continue;
            }
            let direction = if end.1 > start.1 { 1 } else { -1 };
            edges.push(Edge {
                x0: start.0,
                y0: start.1,
                x1: end.0,
                y1: end.1,
                direction,
                y_min: start.1.min(end.1),
                y_max: start.1.max(end.1),
                index: edges.len(),
            });
        }
    }
    edges
}

pub(crate) fn fill_scanline(
    subpaths: &[SubPath],
    rule: FillRule,
    width: usize,
    height: usize,
    coverage: &mut [f32],
) {
    let edges = build_edges(subpaths);
    if edges.is_empty() {
        return;
    }
    // Bound the per-fill work to avoid CPU DoS (issue #627) without dropping the fill
    // (issue #1325): when one row per pixel does not fit the budget, sample every
    // `step`-th pixel row and replicate its coverage over the rows it stands for.
    let per_row_work = edges.len().saturating_mul(SUB_ROWS).max(1);
    let row_budget = (MAX_SCANLINE_WORK / per_row_work).max(1);
    let step = height.div_ceil(row_budget).max(1);
    if step == 1 {
        // Exact path: an active-edge list only visits edges that can cross each sample
        // row, instead of rescanning every edge of the path for all canvas rows. The
        // crossing set and its order are identical to the full scan, so coverage is
        // byte-for-byte unchanged.
        fill_scanline_exact(&edges, rule, width, height, coverage);
    } else {
        fill_scanline_sampled(&edges, rule, width, height, step, coverage);
    }
}

/// Exact scanline fill used when every pixel row is sampled (`step == 1`).
fn fill_scanline_exact(
    edges: &[Edge],
    rule: FillRule,
    width: usize,
    height: usize,
    coverage: &mut [f32],
) {
    let mut starts: Vec<usize> = (0..edges.len()).collect();
    starts.sort_by(|&a, &b| edges[a].y_min.total_cmp(&edges[b].y_min));
    let mut active: Vec<usize> = Vec::new();
    let mut next = 0usize;
    let mut crossings: Vec<(f32, i32, usize)> = Vec::new();
    // Rows above/below every edge cannot receive coverage; skipping them is exact
    // because the caller clears the buffer before the fill.
    let mut y_min = f32::INFINITY;
    let mut y_max = f32::NEG_INFINITY;
    for edge in edges {
        y_min = y_min.min(edge.y_min);
        y_max = y_max.max(edge.y_max);
    }
    let row_start = if y_min.is_finite() {
        (y_min.max(0.0).floor() as usize).min(height)
    } else {
        0
    };
    let row_end = if y_max.is_finite() {
        (y_max.min(height as f32).ceil() as usize).min(height)
    } else {
        height
    };
    for pixel_y in row_start..row_end {
        for sub_row in 0..SUB_ROWS {
            let y = pixel_y as f32 + (sub_row as f32 + 0.5) / SUB_ROWS as f32;
            while next < starts.len() && edges[starts[next]].y_min <= y {
                active.push(starts[next]);
                next += 1;
            }
            active.retain(|&index| edges[index].y_max > y);
            crossings.clear();
            for &index in &active {
                let edge = &edges[index];
                let t = (y - edge.y0) / (edge.y1 - edge.y0);
                let x = edge.x0 + t * (edge.x1 - edge.x0);
                if x.is_finite() {
                    crossings.push((x, edge.direction, edge.index));
                }
            }
            if crossings.len() < 2 {
                continue;
            }
            // `sort_by` is stable, so ordering equal-x crossings by original edge index
            // reproduces the full scan's insertion order exactly.
            crossings.sort_by(|a, b| a.0.total_cmp(&b.0).then_with(|| a.2.cmp(&b.2)));
            let base = pixel_y * width;
            add_crossing_spans(&crossings, rule, width, &mut coverage[base..base + width]);
        }
    }
}

/// Budgeted scanline fill that samples every `step`-th row and replicates it.
fn fill_scanline_sampled(
    edges: &[Edge],
    rule: FillRule,
    width: usize,
    height: usize,
    step: usize,
    coverage: &mut [f32],
) {
    let mut crossings: Vec<(f32, i32, usize)> = Vec::new();
    for sample in 0..height.div_ceil(step) {
        let pixel_y = sample * step;
        let rows_end = (pixel_y + step).min(height);
        for sub_row in 0..SUB_ROWS {
            let y = pixel_y as f32 + (sub_row as f32 + 0.5) / SUB_ROWS as f32;
            crossings.clear();
            for edge in edges {
                let inner = (edge.y0 <= y && y < edge.y1) || (edge.y1 <= y && y < edge.y0);
                if !inner {
                    continue;
                }
                let t = (y - edge.y0) / (edge.y1 - edge.y0);
                let x = edge.x0 + t * (edge.x1 - edge.x0);
                if x.is_finite() {
                    crossings.push((x, edge.direction, edge.index));
                }
            }
            if crossings.len() < 2 {
                continue;
            }
            // Stable sort by x preserves the original edge order for equal crossings,
            // exactly like the pre-existing full scan.
            crossings.sort_by(|a, b| a.0.total_cmp(&b.0));
            let base = pixel_y * width;
            add_crossing_spans(&crossings, rule, width, &mut coverage[base..base + width]);
        }
        // Replicate the sampled row over the rows it stands for. With `step == 1` the
        // range is empty, so the exact per-pixel path is byte-for-byte unchanged.
        let row_start = pixel_y * width;
        for row in (pixel_y + 1)..rows_end {
            coverage.copy_within(row_start..row_start + width, row * width);
        }
    }
}

/// Adds the spans between sorted crossings to one pixel row.
fn add_crossing_spans<T: Copy>(
    crossings: &[(f32, i32, T)],
    rule: FillRule,
    width: usize,
    row: &mut [f32],
) {
    let mut winding = 0i32;
    let mut parity = 0i32;
    for pair in crossings.windows(2) {
        winding += pair[0].1;
        parity += pair[0].1.abs();
        let inside = match rule {
            FillRule::NonZero => winding != 0,
            FillRule::EvenOdd => parity % 2 != 0,
        };
        if !inside {
            continue;
        }
        add_span_coverage(pair[0].0, pair[1].0, width, row);
    }
}

/// Adds horizontal span `[x0, x1)` coverage to one pixel row (`1/SUB_ROWS` weight).
pub(crate) fn add_span_coverage(x0: f32, x1: f32, width: usize, row: &mut [f32]) {
    if !x0.is_finite() || !x1.is_finite() || x1 <= x0 {
        return;
    }
    let weight = 1.0 / SUB_ROWS as f32;
    let start = x0.max(0.0);
    let end = x1.min(width as f32);
    if end <= start {
        return;
    }
    let first = start.floor() as usize;
    let last = (end.ceil() as usize).min(width);
    // Pixels fully inside the span have `overlap == 1.0`, so the per-pixel min/max
    // expression reduces exactly to `(pixel + weight).min(1.0)`. Only the (at most
    // two) boundary pixels need the general expression; this is byte-identical.
    let interior_start = (start.ceil() as usize).clamp(first, last);
    let interior_end = (end.floor() as usize).clamp(interior_start, last);
    for (offset, pixel) in row[first..interior_start].iter_mut().enumerate() {
        let pixel_index = first + offset;
        let overlap = (end.min(pixel_index as f32 + 1.0) - start.max(pixel_index as f32)).max(0.0);
        *pixel = (*pixel + overlap * weight).min(1.0);
    }
    for pixel in &mut row[interior_start..interior_end] {
        *pixel = (*pixel + weight).min(1.0);
    }
    for (offset, pixel) in row[interior_end..last].iter_mut().enumerate() {
        let pixel_index = interior_end + offset;
        let overlap = (end.min(pixel_index as f32 + 1.0) - start.max(pixel_index as f32)).max(0.0);
        *pixel = (*pixel + overlap * weight).min(1.0);
    }
}

#[cfg(test)]
#[path = "shape_tests.rs"]
mod shape_tests;
