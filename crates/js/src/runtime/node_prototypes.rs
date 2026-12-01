//! Prototype wiring for DOM wrappers.
//!
//! WHATWG HTML §3.2.6 gives every element an interface object and Web IDL §3.7.5
//! requires instances to be created from it, so `element instanceof HTMLMetaElement`
//! has to answer the same way it does in a browser: frameworks probe those globals
//! directly inside callbacks, where a `ReferenceError` aborts their work.

use boa_engine::{Context, JsObject, js_string};

/// WHATWG HTML §3.2.6: the element interface for a local name. The generic rule
/// (`HTML` + capitalised name + `Element`) covers most tags; this table holds the
/// irregulars the specification assigns to a differently named interface.
pub(crate) fn html_interface_name(tag: &str) -> String {
    let mapped = match tag {
        "a" => "HTMLAnchorElement",
        "img" => "HTMLImageElement",
        "p" => "HTMLParagraphElement",
        "ul" => "HTMLUListElement",
        "ol" => "HTMLOListElement",
        "li" => "HTMLLIElement",
        "br" => "HTMLBRElement",
        "hr" => "HTMLHRElement",
        "dl" | "dd" | "dt" => "HTMLDListElement",
        "q" | "blockquote" => "HTMLQuoteElement",
        "tr" => "HTMLTableRowElement",
        "td" | "th" => "HTMLTableCellElement",
        "thead" | "tbody" | "tfoot" => "HTMLTableSectionElement",
        "caption" => "HTMLTableCaptionElement",
        "col" | "colgroup" => "HTMLTableColElement",
        "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => "HTMLHeadingElement",
        "ins" | "del" => "HTMLModElement",
        "dir" => "HTMLDirectoryElement",
        "font" => "HTMLFontElement",
        "menu" => "HTMLMenuElement",
        "marquee" => "HTMLMarqueeElement",
        "frame" => "HTMLFrameElement",
        "frameset" => "HTMLFrameSetElement",
        "param" => "HTMLParamElement",
        "basefont" => "HTMLBaseFontElement",
        "slot" => "HTMLSlotElement",
        "object" => "HTMLObjectElement",
        "map" => "HTMLMapElement",
        "address" => "HTMLAddressElement",
        _ => "",
    };
    if !mapped.is_empty() {
        return mapped.to_string();
    }
    let mut name = String::from("HTML");
    let mut chars = tag.chars();
    if let Some(first) = chars.next() {
        name.extend(first.to_uppercase());
    }
    name.push_str(chars.as_str());
    name.push_str("Element");
    name
}

/// The interface name a wrapper of this node kind must inherit from.
pub(crate) fn interface_prototype_name(
    is_shadow_root: bool,
    element_name: Option<&str>,
    is_text: bool,
) -> String {
    if is_shadow_root {
        return "ShadowRoot".to_string();
    }
    if let Some(tag) = element_name {
        return html_interface_name(tag);
    }
    if is_text {
        return "Text".to_string();
    }
    "Node".to_string()
}

/// Resolve the realm's `prototype` for the interface, falling back along the DOM
/// prototype chain when the realm does not expose that interface yet.
pub(crate) fn resolve_interface_prototype(context: &mut Context, name: &str) -> Option<JsObject> {
    for candidate in [name, "HTMLElement", "Element", "Node"] {
        let resolved = context
            .global_object()
            .get(js_string!(candidate), context)
            .ok()
            .and_then(|value| value.as_object())
            .and_then(|ctor| ctor.get(js_string!("prototype"), context).ok())
            .and_then(|value| value.as_object());
        if resolved.is_some() {
            return resolved;
        }
    }
    None
}
