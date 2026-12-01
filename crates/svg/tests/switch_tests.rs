//! `<switch>` conditional processing (SVG 1.1 §5.10).
//!
//! The engine paints only the first direct child whose `requiredFeatures`,
//! `requiredExtensions` and `systemLanguage` allow it; when none matches, the
//! switch paints nothing. `requiredFeatures`/`requiredExtensions` are always
//! unsupported (the engine has no feature set) and `systemLanguage` is resolved
//! against the fixed English document language.

use megi_svg::{SvgImage, SvgOptions, render_svg};

fn render(body: &str) -> SvgImage {
    let source =
        format!("<svg xmlns='http://www.w3.org/2000/svg' width='100' height='50'>{body}</svg>");
    render_svg(
        source.as_bytes(),
        &SvgOptions {
            width: Some(100),
            height: Some(50),
        },
    )
    .expect("valid SVG")
}

fn pixel(image: &SvgImage, x: u32, y: u32) -> [u8; 4] {
    image.pixel(x, y).expect("pixel in bounds")
}

fn alpha(image: &SvgImage, x: u32, y: u32) -> u8 {
    pixel(image, x, y)[3]
}

fn painted_count(image: &SvgImage) -> usize {
    let mut count = 0;
    for y in 0..image.height {
        for x in 0..image.width {
            if alpha(image, x, y) > 0 {
                count += 1;
            }
        }
    }
    count
}

#[test]
fn switch_paints_only_the_first_matching_child() {
    let image = render(
        "<switch>\
           <rect x='0' y='0' width='40' height='50' fill='#ff0000'/>\
           <rect x='60' y='0' width='40' height='50' fill='#0000ff'/>\
         </switch>",
    );
    assert_eq!(
        pixel(&image, 10, 10),
        [255, 0, 0, 255],
        "the first child without conditional attributes matches"
    );
    assert_eq!(
        alpha(&image, 70, 10),
        0,
        "a later matching child must not be painted"
    );
    assert_eq!(
        painted_count(&image),
        40 * 50,
        "exactly the selected 40x50 child is painted"
    );
}

#[test]
fn switch_skips_a_first_child_with_unsupported_extensions() {
    let image = render(
        "<switch>\
           <rect x='0' width='40' height='50' fill='#ff0000'\
             requiredExtensions='http://example.com/unsupported-extension'/>\
           <rect x='60' width='40' height='50' fill='#0000ff'/>\
         </switch>",
    );
    assert_eq!(
        alpha(&image, 10, 10),
        0,
        "a non-empty requiredExtensions is not supported by the engine"
    );
    assert_eq!(
        pixel(&image, 70, 10),
        [0, 0, 255, 255],
        "the second child is chosen when the first does not match"
    );
}

#[test]
fn switch_skips_a_first_child_with_unsupported_required_features() {
    let image = render(
        "<switch>\
           <rect x='0' width='40' height='50' fill='#ff0000'\
             requiredFeatures='http://www.w3.org/TR/SVG11/feature#Shape'/>\
           <rect x='60' width='40' height='50' fill='#0000ff'/>\
         </switch>",
    );
    assert_eq!(alpha(&image, 10, 10), 0);
    assert_eq!(pixel(&image, 70, 10), [0, 0, 255, 255]);
}

#[test]
fn switch_with_no_matching_child_paints_nothing() {
    let image = render(
        "<switch>\
           <rect width='40' height='50' fill='#ff0000' requiredExtensions='x'/>\
           <rect width='40' height='50' fill='#0000ff'\
             requiredFeatures='http://www.w3.org/TR/SVG11/feature#Path'/>\
         </switch>",
    );
    assert!(
        image.data.iter().all(|byte| *byte == 0),
        "no matching child means no paint"
    );
}

#[test]
fn switch_rejects_an_unknown_system_language() {
    let image = render(
        "<switch>\
           <g systemLanguage='xx-invalid'>\
             <rect width='40' height='50' fill='#ff0000'/>\
           </g>\
           <rect x='60' width='40' height='50' fill='#0000ff'/>\
         </switch>",
    );
    assert_eq!(
        alpha(&image, 10, 10),
        0,
        "a systemLanguage the document language does not satisfy is skipped"
    );
    assert_eq!(pixel(&image, 70, 10), [0, 0, 255, 255]);
}

#[test]
fn switch_accepts_english_in_a_system_language_list() {
    let image = render(
        "<switch>\
           <rect width='40' height='50' fill='#ff0000' systemLanguage='fr, en-US'/>\
           <rect x='60' width='40' height='50' fill='#0000ff'/>\
         </switch>",
    );
    assert_eq!(
        pixel(&image, 10, 10),
        [255, 0, 0, 255],
        "an en-* tag matches the fixed English document language"
    );
    assert_eq!(alpha(&image, 70, 10), 0);
}

#[test]
fn switch_treats_empty_condition_attributes_as_absent() {
    let image = render(
        "<switch>\
           <rect width='40' height='50' fill='#ff0000'\
             requiredFeatures='' requiredExtensions=' '/>\
           <rect x='60' width='40' height='50' fill='#0000ff'/>\
         </switch>",
    );
    assert_eq!(
        pixel(&image, 10, 10),
        [255, 0, 0, 255],
        "empty conditional attributes are not constraints"
    );
    assert_eq!(alpha(&image, 70, 10), 0);
}
