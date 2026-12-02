use super::*;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AccessNode {
    pub role: String,

    pub name: String,

    pub disabled: bool,

    pub hidden: bool,
}

pub(crate) fn attribute(document: &Document, node: NodeId, name: &str) -> Option<String> {
    document
        .try_node(node)
        .and_then(|node| node.as_element())
        .and_then(|element| element.get_attribute(name))
        .map(str::to_owned)
}

pub fn implicit_role(tag: &str) -> Option<&'static str> {
    Some(match tag {
        "a" | "area" => "link",
        "button" => "button",
        "dialog" => "dialog",
        "input" => "textbox",
        "select" => "combobox",
        "textarea" => "textbox",
        "img" => "img",
        "nav" => "navigation",
        "main" => "main",
        "article" => "article",
        "aside" => "complementary",
        "footer" => "contentinfo",
        "header" => "banner",
        "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => "heading",
        "ul" | "ol" => "list",
        "li" => "listitem",
        "table" => "table",
        "form" => "form",
        _ => return None,
    })
}

pub fn role(document: &Document, node: NodeId) -> Option<String> {
    let tag = document
        .try_node(node)
        .and_then(|node| node.as_element())
        .map(|element| element.local_name.clone())?;
    let kind = attribute(document, node, "type").unwrap_or_default();
    if tag == "input" {
        return Some(
            match kind.as_str() {
                "checkbox" => "checkbox",
                "radio" => "radio",
                "button" | "submit" | "reset" => "button",
                "search" => "searchbox",
                _ => implicit_role("input").unwrap_or("textbox"),
            }
            .to_string(),
        );
    }
    if tag == "select" {
        return Some(
            if attribute(document, node, "multiple").is_some() {
                "listbox"
            } else {
                "combobox"
            }
            .to_string(),
        );
    }
    attribute(document, node, "role")
        .filter(|role| !role.trim().is_empty())
        .or_else(|| implicit_role(&tag).map(str::to_owned))
}

pub fn name(document: &Document, node: NodeId) -> String {
    if let Some(label) =
        attribute(document, node, "aria-label").filter(|value| !value.trim().is_empty())
    {
        return label;
    }
    if let Some(ids) = attribute(document, node, "aria-labelledby") {
        let mut out = String::new();
        for id in ids.split_whitespace() {
            if let Some(target) = document.get_element_by_id(id) {
                out.push_str(document.text_content(target).trim());
                out.push(' ');
            }
        }
        let out = out.trim();
        if !out.is_empty() {
            return out.to_string();
        }
    }
    for attr in ["title", "alt", "value", "placeholder"] {
        if let Some(value) =
            attribute(document, node, attr).filter(|value| !value.trim().is_empty())
        {
            return value;
        }
    }
    document
        .text_content(node)
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

pub fn description(document: &Document, node: NodeId) -> String {
    let Some(ids) = attribute(document, node, "aria-describedby") else {
        return String::new();
    };
    ids.split_whitespace()
        .filter_map(|id| document.get_element_by_id(id))
        .map(|target| document.text_content(target))
        .flat_map(|text| {
            text.split_whitespace()
                .map(str::to_owned)
                .collect::<Vec<_>>()
        })
        .collect::<Vec<_>>()
        .join(" ")
}

pub(crate) fn is_closed_dialog(document: &Document, node: NodeId) -> bool {
    document
        .try_node(node)
        .and_then(|n| n.as_element())
        .is_some_and(|el| {
            el.namespace == megi_webview::core::Namespace::Html
                && el.local_name.eq_ignore_ascii_case("dialog")
                && el.get_attribute("open").is_none()
        })
}

pub(crate) fn modal_dialog_order(document: &Document, node: NodeId) -> Option<u32> {
    let el = document.try_node(node)?.as_element()?;
    if el.namespace == megi_webview::core::Namespace::Html
        && el.local_name.eq_ignore_ascii_case("dialog")
        && el.get_attribute("open").is_some()
        && let Some(order) = el.get_attribute("data-megi-modal")
    {
        return Some(order.trim().parse::<u32>().unwrap_or(0));
    }
    None
}

pub fn top_modal_dialog(document: &Document, root: NodeId) -> Option<NodeId> {
    let mut best: Option<(u32, NodeId)> = None;
    for node in document.descendants_inclusive(root) {
        let Some(order) = modal_dialog_order(document, node) else {
            continue;
        };
        if is_hidden(document, node) {
            continue;
        }
        match best {
            Some((best_order, _)) if order < best_order => {}
            _ => best = Some((order, node)),
        }
    }
    best.map(|(_, node)| node)
}

/// Hiding status contributed by one element's own attributes.
///
/// #2386: `aria-hidden` is an enumerated ARIA attribute where "false" means visible,
/// but `hidden` and `inert` are HTML boolean attributes (WHATWG HTML §6.1): presence
/// alone means true, so `hidden="false"` / `inert="false"` still hide the subtree.
fn hides_subtree(document: &Document, node: NodeId) -> bool {
    let aria_hidden = attribute(document, node, "aria-hidden")
        .is_some_and(|value| !value.eq_ignore_ascii_case("false"));
    aria_hidden
        || attribute(document, node, "hidden").is_some()
        || attribute(document, node, "inert").is_some()
        || is_closed_dialog(document, node)
}

pub fn is_hidden(document: &Document, node: NodeId) -> bool {
    if hides_subtree(document, node) {
        return true;
    }
    let mut parent = document.try_node(node).and_then(|node| node.parent);
    while let Some(ancestor) = parent {
        if hides_subtree(document, ancestor) {
            return true;
        }
        parent = document.try_node(ancestor).and_then(|node| node.parent);
    }
    false
}

pub fn is_disabled(document: &Document, node: NodeId) -> bool {
    attribute(document, node, "disabled").is_some()
        || attribute(document, node, "aria-disabled")
            .is_some_and(|value| value.eq_ignore_ascii_case("true"))
}

pub fn collect(document: &Document, root: NodeId) -> Vec<AccessNode> {
    let mut out = Vec::new();
    let nodes: Vec<NodeId> = match top_modal_dialog(document, root) {
        Some(modal) => document.descendants_inclusive(modal).collect(),
        None => document.descendants(root).collect(),
    };
    for node in nodes {
        if is_hidden(document, node) {
            continue;
        }
        let Some(role) = role(document, node) else {
            continue;
        };
        out.push(AccessNode {
            role,
            name: name(document, node),
            disabled: is_disabled(document, node),
            hidden: false,
        });
    }
    out
}
