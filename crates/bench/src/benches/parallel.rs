//! Paired sequential vs parallel benchmarks for Style, Layout, Paint, and Raster (M8).

use super::*;

fn build_style_collection(author_css: &str) -> megi_css::StyleCollection {
    let mut collection = megi_css::create_user_agent_style_collection();
    collection.media =
        megi_css::MediaContext::with_viewport(VIEWPORT_WIDTH as f32, VIEWPORT_HEIGHT as f32);
    collection.add_css(author_css, megi_css::Origin::Author);
    collection
}

fn build_dense_raster_display_list(
    width: u32,
    height: u32,
    rows: usize,
) -> megi_paint::DisplayList {
    let mut dl = megi_paint::DisplayList::with_capacity(rows * 5);
    dl.push(megi_paint::DisplayItem::SolidColor {
        rect: Rect::new(0.0, 0.0, width as f32, height as f32),
        color: megi_css::Color::new(255, 255, 255, 255),
    });
    let r = megi_css::Radius {
        x: megi_css::Length::Px(4.0),
        y: megi_css::Length::Px(4.0),
    };
    let radii = megi_css::BorderRadii {
        top_left: r,
        top_right: r,
        bottom_right: r,
        bottom_left: r,
    };
    let border = megi_paint::BorderSide::new(
        1.0,
        megi_css::BorderStyle::Solid,
        megi_css::Color::new(148, 163, 184, 255),
    );
    let cols = 4usize;
    let cell_w = (width as f32 - 32.0) / cols as f32;
    let row_h = (height as f32) / (rows.div_ceil(cols).max(1) as f32);
    for i in 0..rows {
        let col = i % cols;
        let row = i / cols;
        let x = 16.0 + col as f32 * cell_w;
        let y = 4.0 + row as f32 * row_h;
        let rect = Rect::new(x, y, (cell_w - 8.0).max(20.0), (row_h - 4.0).max(12.0));
        dl.push(megi_paint::DisplayItem::RoundedRect {
            rect,
            radii,
            color: megi_css::Color::new(241, 245, ((i * 19) % 250) as u8, 255),
        });
        dl.push(megi_paint::DisplayItem::RoundedBorder {
            rect,
            sides: [border; 4],
            radii,
        });
        dl.push(megi_paint::DisplayItem::Marker {
            rect: Rect::new(x + 6.0, y + 3.0, 8.0, 8.0),
            color: megi_css::Color::new(30, 41, 59, 255),
            kind: megi_paint::MarkerKind::Disc,
        });
        dl.push(megi_paint::DisplayItem::Text {
            text: format!("Card {i} benchmark line"),
            rect: Rect::new(x + 18.0, y + 2.0, (cell_w - 28.0).max(16.0), 12.0),
            color: megi_css::Color::new(15, 23, 42, 255),
            font_size: 11.0,
            font_family: "sans-serif".to_owned(),
            font_weight: 400,
            font_italic: false,
            advance: 132.0,
            baseline: 10.0,
            letter_spacing: 0.0,
            word_spacing: 0.0,
        });
    }
    dl
}

/// Registers sequential vs multi-threaded benchmark pairs for style, layout, paint, raster,
/// and the combined realistic pipeline.
pub(super) fn register_parallel(suite: &mut Suite, scale: f64) {
    let threads = megi_css::default_parallel_threads();

    // 1. CSS cascade resolution (~10k elements, 130 author rules).
    {
        let target = generators::scale(generators::STYLE_NODES[1], scale);
        let markup = generators::element_document(target);
        let document = Arc::new(megi_html::parse_document(&markup, false));
        let elements = count_elements(&document);
        let author_css = generators::element_author_css();
        let collection = Arc::new(build_style_collection(&author_css));

        let doc_seq = Arc::clone(&document);
        let col_seq = Arc::clone(&collection);
        suite.add(
            BenchEntry::new(
                "parallel/style-10k-seq",
                "parallel",
                format!("{elements} elementos, 1 hilo"),
                move || {
                    black_box(megi_css::resolve_document_styles_from_collection(
                        &doc_seq, &col_seq,
                    ));
                },
            )
            .with_units(elements as f64, "elements"),
        );

        let doc_par = Arc::clone(&document);
        let col_par = Arc::clone(&collection);
        suite.add(
            BenchEntry::new(
                "parallel/style-10k-par",
                "parallel",
                format!("{elements} elementos, {threads} hilos"),
                move || {
                    black_box(megi_css::resolve_document_styles_from_collection_parallel(
                        &doc_par, &col_par, threads,
                    ));
                },
            )
            .with_units(elements as f64, "elements"),
        );
    }

    // 2 & 3 & 5. Realistic ~1 MiB document: layout, display list, and end-to-end pipeline.
    let target_bytes = generators::scale(generators::REALISTIC_TARGET_BYTES, scale);
    let realistic = generators::realistic_document(target_bytes);
    let size_mib = realistic.html.len() as f64 / (1024.0 * 1024.0);
    let document = Arc::new(megi_html::parse_document(&realistic.html, false));
    let style_text = megi_paint::collect_style_text(&document);
    let collection = Arc::new(build_style_collection(&style_text));
    let styles =
        Arc::new(megi_css::resolve_document_styles_from_collection(&document, &collection).0);
    let styled_elements = styles.len();
    let viewport = Rect::new(0.0, 0.0, VIEWPORT_WIDTH as f32, VIEWPORT_HEIGHT as f32);

    if let Some(layout_root) = megi_layout::layout_document(&document, &styles, viewport) {
        let layout_root = Arc::new(layout_root);

        let doc_seq = Arc::clone(&document);
        let st_seq = Arc::clone(&styles);
        suite.add(
            BenchEntry::new(
                "parallel/layout-1mb-seq",
                "parallel",
                format!("{styled_elements} elementos, 1 hilo"),
                move || {
                    black_box(megi_layout::layout_document(&doc_seq, &st_seq, viewport));
                },
            )
            .with_units(styled_elements as f64, "elements"),
        );

        let doc_par = Arc::clone(&document);
        let st_par = Arc::clone(&styles);
        suite.add(
            BenchEntry::new(
                "parallel/layout-1mb-par",
                "parallel",
                format!("{styled_elements} elementos, {threads} hilos"),
                move || {
                    black_box(megi_layout::layout_document_parallel(
                        &doc_par, &st_par, viewport, threads,
                    ));
                },
            )
            .with_units(styled_elements as f64, "elements"),
        );

        let display_list = megi_paint::build_display_list(&layout_root, viewport);
        let item_count = display_list.items.len();

        let root_seq = Arc::clone(&layout_root);
        suite.add(BenchEntry::new(
            "parallel/paint-dl-1mb-seq",
            "parallel",
            format!("{item_count} items, 1 hilo"),
            move || {
                black_box(megi_paint::build_display_list(&root_seq, viewport));
            },
        ));

        let root_par = Arc::clone(&layout_root);
        suite.add(BenchEntry::new(
            "parallel/paint-dl-1mb-par",
            "parallel",
            format!("{item_count} items, {threads} hilos"),
            move || {
                black_box(megi_paint::build_display_list_parallel(
                    &root_par, viewport, threads,
                ));
            },
        ));
    }

    // 4. Dense high-resolution band rasterization (1600x1200, cards filling full viewport).
    {
        let width = 1600u32;
        let height = 1200u32;
        let rows = generators::scale(240, scale);
        let dl = Arc::new(build_dense_raster_display_list(width, height, rows));
        let item_count = dl.items.len();

        let dl_seq = Arc::clone(&dl);
        suite.add(
            BenchEntry::new(
                "parallel/raster-1600x1200-seq",
                "parallel",
                format!("{item_count} items → {width}x{height}, 1 hilo"),
                move || {
                    black_box(megi_paint::rasterize_display_list(&dl_seq, width, height));
                },
            )
            .heavy(),
        );

        let dl_par = Arc::clone(&dl);
        suite.add(
            BenchEntry::new(
                "parallel/raster-1600x1200-par",
                "parallel",
                format!("{item_count} items → {width}x{height}, {threads} hilos"),
                move || {
                    black_box(megi_paint::rasterize_display_list_parallel(
                        &dl_par, width, height, threads,
                    ));
                },
            )
            .heavy(),
        );
    }

    // 5. Combined style + layout + paint + raster on realistic 1 MiB document (1280x1024).
    {
        let pipe_vp = Rect::new(0.0, 0.0, 1280.0, 1024.0);
        let doc_seq = Arc::clone(&document);
        let col_seq = Arc::clone(&collection);
        suite.add(
            BenchEntry::new(
                "parallel/pipeline-1mb-seq",
                "parallel",
                format!("{size_mib:.2} MiB styles+layout+dl+raster 1280x1024, 1 hilo"),
                move || {
                    let (st, _) =
                        megi_css::resolve_document_styles_from_collection(&doc_seq, &col_seq);
                    let root = megi_layout::layout_document(&doc_seq, &st, pipe_vp).expect("seq");
                    let dl = megi_paint::build_display_list(&root, pipe_vp);
                    black_box(megi_paint::rasterize_display_list(&dl, 1280, 1024));
                },
            )
            .heavy(),
        );

        let doc_par = Arc::clone(&document);
        let col_par = Arc::clone(&collection);
        suite.add(
            BenchEntry::new(
                "parallel/pipeline-1mb-par",
                "parallel",
                format!("{size_mib:.2} MiB styles+layout+dl+raster 1280x1024, {threads} hilos"),
                move || {
                    let (st, _) = megi_css::resolve_document_styles_from_collection_parallel(
                        &doc_par, &col_par, threads,
                    );
                    let root =
                        megi_layout::layout_document_parallel(&doc_par, &st, pipe_vp, threads)
                            .expect("par");
                    let dl = megi_paint::build_display_list_parallel(&root, pipe_vp, threads);
                    black_box(megi_paint::rasterize_display_list_parallel(
                        &dl, 1280, 1024, threads,
                    ));
                },
            )
            .heavy(),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parallel_benchmark_paths_match_sequential_outputs() {
        let realistic = generators::realistic_document(64 * 1024);
        let doc = megi_html::parse_document(&realistic.html, false);
        let css = megi_paint::collect_style_text(&doc);
        let col = build_style_collection(&css);
        let threads = 4usize;

        let (st_seq, ps_seq) = megi_css::resolve_document_styles_from_collection(&doc, &col);
        let (st_par, ps_par) =
            megi_css::resolve_document_styles_from_collection_parallel(&doc, &col, threads);
        assert_eq!(st_seq, st_par, "style benchmark mismatch");
        assert_eq!(ps_seq, ps_par, "pseudo style benchmark mismatch");

        let viewport = Rect::new(0.0, 0.0, 800.0, 600.0);
        let root_seq = megi_layout::layout_document(&doc, &st_seq, viewport).expect("seq layout");
        let root_par =
            megi_layout::layout_document_parallel(&doc, &st_par, viewport, threads).expect("par");
        assert_eq!(root_seq.children.len(), root_par.children.len());
        let dl_seq = megi_paint::build_display_list(&root_seq, viewport);
        let dl_par_same_tree =
            megi_paint::build_display_list_parallel(&root_seq, viewport, threads);
        assert_eq!(dl_seq, dl_par_same_tree, "display list benchmark mismatch");
        let dl_par = megi_paint::build_display_list_parallel(&root_par, viewport, threads);
        assert_eq!(dl_seq.items.len(), dl_par.items.len());

        let pix_seq = megi_paint::rasterize_display_list(&dl_seq, 800, 600);
        let pix_par = megi_paint::rasterize_display_list_parallel(&dl_par, 800, 600, threads);
        assert_eq!(pix_seq.pixels, pix_par.pixels, "raster pixels mismatch");

        let dense_dl = build_dense_raster_display_list(640, 480, 60);
        let d_seq = megi_paint::rasterize_display_list(&dense_dl, 640, 480);
        let d_par = megi_paint::rasterize_display_list_parallel(&dense_dl, 640, 480, threads);
        assert_eq!(d_seq.pixels, d_par.pixels, "dense raster pixels mismatch");
    }
}
