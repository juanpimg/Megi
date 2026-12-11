//! Intrinsic size of a replaced element, from its attributes and its tag.
//!
//! HTML §15.4 (`size=N` on a text field), §4.10.5.1 (submit/reset/button labels)
//! and §4.10.5.3.5 (a single-line text field is 20 characters wide) refine the
//! generic 300x150 / 20x20 box that [`replaced_default_size`] returns. The
//! caller has already resolved whatever the layout of the substitute produced
//! (`width`/`height` attributes and, for `<select>`, the option label).

use megi_core::ElementData;

use super::cache::replaced_default_size;

/// Reads a non-negative CSS pixel attribute, tolerating a `px` suffix.
fn attribute_number(element: Option<&ElementData>, name: &str) -> Option<f32> {
    element
        .and_then(|el| el.get_attribute(name))
        .and_then(|value| value.trim().trim_end_matches("px").parse::<f32>().ok())
        .filter(|value| value.is_finite() && *value >= 0.0 && *value <= 10000.0)
}

/// The `type` of an `<input>`, lowercased and trimmed.
fn input_type(element: Option<&ElementData>) -> String {
    element
        .map(|el| {
            el.get_attribute("type")
                .unwrap_or_default()
                .trim()
                .to_ascii_lowercase()
        })
        .unwrap_or_default()
}

/// Intrinsic size of the replaced box for `tag`.
///
/// `label_width` carries the text width of a `<select>` label or of a
/// button-like input's label; both are measured by the caller.
pub(super) fn intrinsic_size(
    tag: &str,
    element: Option<&ElementData>,
    label_width: Option<f32>,
) -> (f32, f32) {
    let (default_width, default_height) = replaced_default_size(tag);
    let attribute_width = attribute_number(element, "width");
    let attribute_height = attribute_number(element, "height");
    // HTML §15.4: <input size=N> sizes a text field to roughly N average
    // character advances (~8px at the default font). google.com's search box
    // uses size=57 (#2247).
    let size_width = if tag == "input" {
        attribute_number(element, "size").map(|size| (size * 8.0).max(20.0))
    } else {
        None
    };
    // HTML §4.10.5.3.5: a single-line text field is 20 characters wide unless
    // `size` says otherwise, so an `<input>` with only a placeholder gets a
    // field the text fits in. The 20x20 default is the checkbox/radio box.
    let type_ = input_type(element);
    let text_field = tag == "input"
        && matches!(
            type_.as_str(),
            "" | "text" | "search" | "email" | "password" | "url" | "tel"
        );
    let text_field_width = text_field.then_some(20.0 * 8.0);
    (
        attribute_width
            .or(size_width)
            .or(label_width)
            .or(text_field_width)
            .unwrap_or(default_width),
        attribute_height.unwrap_or(default_height),
    )
}
