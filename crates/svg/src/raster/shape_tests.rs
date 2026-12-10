//! Exactness tests for the SVG scanline fill paths.

use super::*;

fn subpath(points: &[(f32, f32)], closed: bool) -> SubPath {
    SubPath {
        points: points.to_vec(),
        closed,
    }
}

/// The active-edge path must reproduce the full scan bit for bit.
fn assert_exact_matches_full_scan(
    subpaths: &[SubPath],
    rule: FillRule,
    width: usize,
    height: usize,
) {
    let edges = build_edges(subpaths);
    let mut exact = vec![0.0f32; width * height];
    let mut full_scan = vec![0.0f32; width * height];
    fill_scanline_exact(&edges, rule, width, height, &mut exact);
    fill_scanline_sampled(&edges, rule, width, height, 1, &mut full_scan);
    assert_eq!(exact, full_scan);
}

#[test]
fn active_edge_fill_matches_the_full_scan_for_common_shapes() {
    let square = subpath(
        &[(2.5, 3.25), (18.75, 3.25), (18.75, 14.5), (2.5, 14.5)],
        true,
    );
    let triangle = subpath(&[(1.0, 1.0), (30.0, 7.0), (7.0, 28.0)], true);
    let star = subpath(
        &[
            (20.0, 1.0),
            (24.0, 15.0),
            (38.0, 15.0),
            (27.0, 23.0),
            (31.0, 37.0),
            (20.0, 29.0),
            (9.0, 37.0),
            (13.0, 23.0),
            (2.0, 15.0),
            (16.0, 15.0),
        ],
        true,
    );
    let partial = subpath(
        &[(-4.0, 2.0), (12.0, 2.0), (12.0, 40.0), (-4.0, 40.0)],
        true,
    );
    let offscreen = subpath(&[(100.0, 100.0), (120.0, 100.0), (120.0, 140.0)], true);
    let horizontal_edges = subpath(
        &[
            (1.0, 5.0),
            (30.0, 5.0),
            (30.0, 5.0),
            (30.0, 20.0),
            (1.0, 20.0),
        ],
        true,
    );
    let comb = subpath(
        &(0..40)
            .map(|i| {
                let x = i as f32 * 2.0 + 0.25;
                let y = if i % 2 == 0 { 1.0 } else { 35.0 };
                (x, y)
            })
            .collect::<Vec<_>>(),
        true,
    );
    for rule in [FillRule::NonZero, FillRule::EvenOdd] {
        for shape in [
            &square,
            &triangle,
            &star,
            &partial,
            &offscreen,
            &horizontal_edges,
            &comb,
        ] {
            assert_exact_matches_full_scan(std::slice::from_ref(shape), rule, 40, 40);
        }
    }
}

#[test]
fn multiple_subpaths_keep_the_same_winding() {
    let outer = subpath(&[(0.0, 0.0), (60.0, 0.0), (60.0, 60.0), (0.0, 60.0)], true);
    let inner = subpath(
        &[(15.0, 15.0), (15.0, 45.0), (45.0, 45.0), (45.0, 15.0)],
        true,
    );
    for rule in [FillRule::NonZero, FillRule::EvenOdd] {
        assert_exact_matches_full_scan(&[outer.clone(), inner.clone()], rule, 64, 64);
    }
}

#[test]
fn interior_span_fast_path_matches_the_general_overlap_formula() {
    // The fast path replaces `overlap * weight` with `weight` for fully covered
    // pixels; compare against the original per-pixel expression bit for bit.
    fn reference(x0: f32, x1: f32, width: usize, row: &[f32]) -> Vec<f32> {
        let weight = 1.0 / SUB_ROWS as f32;
        let start = x0.max(0.0);
        let end = x1.min(width as f32);
        let mut out = row.to_vec();
        if end <= start {
            return out;
        }
        let first = start.floor() as usize;
        let last = (end.ceil() as usize).min(width);
        for (offset, pixel) in out[first..last].iter_mut().enumerate() {
            let pixel_index = first + offset;
            let overlap =
                (end.min(pixel_index as f32 + 1.0) - start.max(pixel_index as f32)).max(0.0);
            *pixel = (*pixel + overlap * weight).min(1.0);
        }
        out
    }

    let initial_rows = [[0.0f32; 8], [0.25; 8], [0.5; 8], [0.75; 8], [1.0; 8]];
    for start in [-1.0, 0.0, 0.25, 0.5, 1.0, 2.75, 8.0] {
        for end in [0.0, 0.5, 1.25, 2.0, 4.5, 7.0, 8.0, 9.0] {
            for initial in &initial_rows {
                let mut fast = initial.to_vec();
                add_span_coverage(start, end, 8, &mut fast);
                let expected = reference(start, end, 8, initial);
                assert_eq!(fast, expected, "span {start}..{end}");
            }
        }
    }
}
