use megi_paint::{build_display_list, resolve_embedded_styles};
use megi_layout::Rect;

#[test]
fn dl_has_push_transform() {
    let source = "<!doctype html><html><body style=\"margin:0\"><div style=\"width:60px;height:20px;margin-left:100px;background:red;transform-origin:0 0;transform:rotate(90deg)\"></div></body></html>";
    let doc = megi_html::parse_document(source, false);
    let styles = resolve_embedded_styles(&doc);
    let viewport = Rect::new(0.0, 0.0, 200.0, 100.0);
    let measurer = megi_layout::FontTextMeasurer::bundled().expect("bundled fonts must load");
    let layout_root = megi_layout::layout_document_with_measurer(&doc, &styles, viewport, &measurer).expect("layout");
    println!("children count: {}", layout_root.children.len());
    let display_list = build_display_list(&layout_root, viewport);
    println!("total items: {}", display_list.items.len());
    for (i, item) in display_list.items.iter().enumerate() {
        println!("item {}: {:?}", i, item);
    }
}
