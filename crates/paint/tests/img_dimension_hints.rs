//! WHATWG HTML §15.2.6: `<img width height>` are presentational hints (#hola).

use megi_css::Length;

fn img_style(attributes: &str) -> megi_css::ComputedStyle {
    let html = format!("<!doctype html><html><body><img src=\"x.png\" {attributes}></body></html>");
    let doc = megi_html::parse_document(&html, false);
    let styles = megi_paint::resolve_embedded_styles(&doc);
    let img = doc
        .descendants(doc.root())
        .find(|id| {
            doc.node(*id)
                .as_element()
                .is_some_and(|element| element.local_name == "img")
        })
        .expect("img element");
    styles.get(&img).expect("img style").clone()
}

#[test]
fn attributes_are_a_hint_below_the_author_inline_style() {
    // hola.com's hero is `<img width="1920" height="1080" style="width:100%;height:auto">`.
    // The attribute height must not turn the explicit `height:auto` into 1080px.
    let style = img_style("width=\"1920\" height=\"1080\" style=\"width:100%;height:auto\"");
    assert_eq!(style.width, Length::Percent(100.0));
    assert_eq!(style.height, Length::Auto);
}

#[test]
fn attributes_size_an_img_without_css() {
    let style = img_style("width=\"640\" height=\"480\"");
    assert_eq!(style.width, Length::Px(640.0));
    assert_eq!(style.height, Length::Px(480.0));
}
