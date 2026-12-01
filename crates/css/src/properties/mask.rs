//! Computed `mask-image` (CSS Masking 1 §6.1).
//!
//! `mask-image` accepts a comma-separated `<image>#` list. Every layer is either
//! a `url()` image (decoded by the render crate) or a gradient (rasterized by
//! the painter); the computed list keeps the authored order. URL parsing is
//! shared with `background-image` so data URIs behave identically in both
//! properties. Unsupported components are dropped, matching the tolerant
//! contract of `parse_background_image_component` (the layer then paints
//! nothing, i.e. stays fully transparent).

use super::Declarations;
use super::parse::{parse_background_image_component, split_top_level_commas};
use crate::properties::values::MaskLayer;

/// Maximum number of computed `mask-image` layers (CSS Masking 1 §6.1 allows
/// `#`, unbounded; the cap bounds per-box paint work like `MAX_BACKGROUND_LAYERS`).
pub(crate) const MAX_MASK_LAYERS: usize = 32;

/// Computes the `mask-image` / `-webkit-mask-image` layer list, top-first.
///
/// CSS Masking 1 §6.1: the standard property wins over the prefixed alias when
/// both are present. `none` (and values without any usable `<image>`) compute to
/// an empty list, i.e. no mask.
pub(crate) fn compute_mask_layers(
    entries: &Declarations<'_>,
    font_size: f32,
    root_font_size: f32,
    current_color: crate::Color,
) -> Vec<MaskLayer> {
    let Some(declaration) = entries
        .get("mask-image")
        .or_else(|| entries.get("-webkit-mask-image"))
    else {
        return Vec::new();
    };
    let mut layers = Vec::new();
    for component in split_top_level_commas(&declaration.raw_value) {
        if layers.len() >= MAX_MASK_LAYERS {
            break;
        }
        let (image, gradient) =
            parse_background_image_component(&component, font_size, root_font_size, current_color);
        if let Some(gradient) = gradient {
            layers.push(MaskLayer::Gradient(gradient));
        } else if let Some(image) = image {
            layers.push(MaskLayer::Image(image));
        }
    }
    layers
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::properties::Declarations;
    use crate::properties::values::Gradient;
    use crate::rule::Declaration;

    fn gradient_of(layer: &MaskLayer) -> Option<&std::sync::Arc<Gradient>> {
        match layer {
            MaskLayer::Gradient(gradient) => Some(gradient),
            MaskLayer::Image(_) => None,
        }
    }

    fn decl(value: &str) -> Declaration {
        Declaration {
            name: "mask-image".to_owned(),
            value: Vec::new(),
            important: false,
            raw_value: value.to_owned(),
        }
    }

    fn compute(value: &str) -> Vec<MaskLayer> {
        let declaration = decl(value);
        compute_mask_layers(
            &Declarations::new([("mask-image", &declaration)]),
            16.0,
            16.0,
            crate::Color::BLACK,
        )
    }

    fn urls(layers: &[MaskLayer]) -> Vec<&str> {
        layers
            .iter()
            .filter_map(|layer| match layer {
                MaskLayer::Image(url) => Some(url.as_str()),
                MaskLayer::Gradient(_) => None,
            })
            .collect()
    }

    #[test]
    fn mask_image_accepts_a_data_uri() {
        let uri = "data:image/png;base64,iVBORw0KGgo=";
        assert_eq!(urls(&compute(&format!("url(\"{uri}\")"))), vec![uri]);
    }

    #[test]
    fn webkit_alias_is_used_when_standard_is_absent() {
        let declaration = decl("url(mask.svg)");
        let layers = compute_mask_layers(
            &Declarations::new([("-webkit-mask-image", &declaration)]),
            16.0,
            16.0,
            crate::Color::BLACK,
        );
        assert_eq!(urls(&layers), vec!["mask.svg"]);
    }

    #[test]
    fn standard_property_wins_over_the_alias() {
        let standard = decl("url(standard.svg)");
        let prefixed = decl("url(prefixed.svg)");
        let layers = compute_mask_layers(
            &Declarations::new([("-webkit-mask-image", &prefixed), ("mask-image", &standard)]),
            16.0,
            16.0,
            crate::Color::BLACK,
        );
        assert_eq!(urls(&layers), vec!["standard.svg"]);
    }

    #[test]
    fn none_computes_to_no_layers() {
        assert!(compute("none").is_empty());
    }

    #[test]
    fn gradient_layers_are_kept_in_order() {
        let layers = compute("linear-gradient(red, blue), url(a.svg)");
        assert_eq!(layers.len(), 2);
        assert!(gradient_of(&layers[0]).is_some());
        assert_eq!(urls(&layers), vec!["a.svg"]);
    }

    #[test]
    fn multiple_layers_keep_their_kind() {
        let layers =
            compute("url(a.svg), linear-gradient(to right, transparent, black), url(b.svg)");
        assert_eq!(layers.len(), 3);
        assert_eq!(urls(&layers), vec!["a.svg", "b.svg"]);
        assert!(gradient_of(&layers[1]).is_some());
    }

    #[test]
    fn unsupported_components_are_dropped() {
        let layers = compute("url(a.svg), nonsense, 42px");
        assert_eq!(urls(&layers), vec!["a.svg"]);
    }

    #[test]
    fn layer_count_is_capped() {
        let value = vec!["url(x.svg)"; MAX_MASK_LAYERS + 4].join(", ");
        assert_eq!(compute(&value).len(), MAX_MASK_LAYERS);
    }
}
