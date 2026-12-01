use super::*;

// Gap-fill DOM/BOM bindings (split verbatim from the former monolithic gap_apis.rs).
mod canvas;
mod canvas_paths;
mod canvas_support;
mod frames;
mod inner_text;
mod install;
mod nodes;
mod slots;
mod webgl;
mod webgl_buffers;

pub(crate) use canvas::*;
pub(crate) use frames::*;
pub(crate) use inner_text::*;
pub(crate) use install::*;
pub(crate) use nodes::*;
pub(crate) use slots::*;

#[cfg(test)]
mod dataset_name_tests {
    use crate::runtime::dataset::{attribute_from_map_key, map_key_from_attribute};

    #[test]
    fn dataset_camel_case_follows_domstringmap_rules() {
        assert_eq!(
            map_key_from_attribute("data-foo-bar"),
            Some("fooBar".into())
        );
        assert_eq!(map_key_from_attribute("data-a-é"), Some("a-é".into()));
        assert_eq!(map_key_from_attribute("data-x-1"), Some("x-1".into()));
        // Per HTML spec, a dash followed by an ASCII lower alpha is removed even
        // when it is the first character of the suffix: "data--foo" -> "Foo".
        assert_eq!(map_key_from_attribute("data--foo"), Some("Foo".into()));
        assert_eq!(map_key_from_attribute("data-ß"), Some("ß".into()));
        assert_eq!(map_key_from_attribute("role"), None);
    }

    #[test]
    fn dataset_attribute_names_are_the_inverse_of_the_map_keys() {
        assert_eq!(
            attribute_from_map_key("fooBar"),
            Some("data-foo-bar".into())
        );
        assert_eq!(attribute_from_map_key("x-1"), Some("data-x-1".into()));
        // Names that would not round-trip are rejected by the setter (HTML §3.2.6.6).
        assert_eq!(attribute_from_map_key("data-x"), None);
        assert_eq!(attribute_from_map_key("has-dash"), None);
    }
}
