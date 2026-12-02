//! DOM node payload types and the error type returned by mutation helpers.

use std::fmt;

use crate::NodeId;

/// Document compatibility / quirks mode per WHATWG DOM §4.5 & HTML §13.2.6.4.1.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum QuirksMode {
    #[default]
    NoQuirks,
    Quirks,
    LimitedQuirks,
}

/// Namespace of an element or attribute per WHATWG Infra / DOM Living Standard.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub enum Namespace {
    #[default]
    Html,
    Svg,
    MathMl,
    XLink,
    Xml,
    Xmlns,
    None,
}

impl Namespace {
    pub const fn uri(self) -> Option<&'static str> {
        match self {
            Self::Html => Some("http://www.w3.org/1999/xhtml"),
            Self::Svg => Some("http://www.w3.org/2000/svg"),
            Self::MathMl => Some("http://www.w3.org/1998/Math/MathML"),
            Self::XLink => Some("http://www.w3.org/1999/xlink"),
            Self::Xml => Some("http://www.w3.org/XML/1998/namespace"),
            Self::Xmlns => Some("http://www.w3.org/2000/xmlns/"),
            Self::None => None,
        }
    }
}

/// Error returned by the browser-style DOM mutation helpers
/// (`Document::remove_child`, `Document::insert_before_child`,
/// `Document::replace_all_children`, `Document::set_text_content`, ...).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DomError {
    UnknownNode(NodeId),

    NotAnElement(NodeId),
    /// The node is not a child of the given parent, so DOM-style removal is impossible.
    NotAChild {
        parent: NodeId,
        child: NodeId,
    },

    HierarchyRequest {
        parent: NodeId,
        child: NodeId,
    },

    CannotHaveChildren(NodeId),

    DetachedNode(NodeId),

    NodeLimitExceeded,
}

impl fmt::Display for DomError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnknownNode(node) => {
                write!(f, "node {node:?} does not belong to this document")
            }
            Self::NotAnElement(node) => write!(f, "node {node:?} is not an element"),
            Self::NotAChild { parent, child } => {
                write!(f, "node {child:?} is not a child of {parent:?}")
            }
            Self::HierarchyRequest { parent, child } => write!(
                f,
                "cannot move node {child:?} under {parent:?}: hierarchy request error"
            ),
            Self::CannotHaveChildren(node) => {
                write!(f, "node {node:?} cannot have children")
            }
            Self::DetachedNode(node) => {
                write!(f, "node {node:?} is detached and has no parent")
            }
            Self::NodeLimitExceeded => write!(f, "node limit exceeded"),
        }
    }
}

impl std::error::Error for DomError {}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Attribute {
    pub namespace: Namespace,
    pub prefix: Option<String>,
    pub local_name: String,
    pub value: String,
}

impl Attribute {
    pub fn new(local_name: impl Into<String>, value: impl Into<String>) -> Self {
        Self {
            namespace: Namespace::None,
            prefix: None,
            local_name: local_name.into(),
            value: value.into(),
        }
    }

    pub fn with_namespace(
        namespace: Namespace,
        prefix: Option<String>,
        local_name: impl Into<String>,
        value: impl Into<String>,
    ) -> Self {
        Self {
            namespace,
            prefix,
            local_name: local_name.into(),
            value: value.into(),
        }
    }
}

pub const MAX_ATTRIBUTES_PER_ELEMENT: usize = 256;
/// Maximum bytes kept for one attribute value (2 MiB).
///
/// A single attribute can legitimately carry binary data: `data:` URLs for images/fonts,
/// and the synthetic `<img src="data:image/svg+xml;base64,…">` that replaces an inline
/// `<svg>`. The inline-SVG pass accepts up to 1 MiB of serialized markup, whose base64
/// encoding is ~1.33 MiB, so the old 64 KiB cap silently truncated real pages (sqlite.org
/// ships 50 KiB pikchr diagrams). Values above this bound are still dropped/truncated.
pub const MAX_ATTRIBUTE_VALUE_BYTES: usize = 2 * 1024 * 1024;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ElementData {
    pub namespace: Namespace,
    pub prefix: Option<String>,
    pub local_name: String,
    pub attributes: Vec<Attribute>,
    /// For `<template>` elements in the HTML namespace, holds the [`NodeId`] of its
    /// inert `DocumentFragment` allocated within the same `Document` arena.
    pub template_contents: Option<NodeId>,
}

impl ElementData {
    pub fn new(namespace: Namespace, local_name: impl Into<String>) -> Self {
        Self {
            namespace,
            prefix: None,
            local_name: local_name.into(),
            attributes: Vec::new(),
            template_contents: None,
        }
    }

    /// Returns the DOM `tagName`: uppercased local name for HTML elements, unchanged for
    /// foreign (SVG/MathML) elements, matching WHATWG DOM §4.4 "element tag name".
    pub fn tag_name(&self) -> String {
        if self.namespace == Namespace::Html {
            self.local_name.to_ascii_uppercase()
        } else {
            self.local_name.clone()
        }
    }

    /// Returns `true` when an attribute with `name` is present.
    ///
    /// HTML elements compare names ASCII case-insensitively (DOM behaviour); foreign
    /// elements compare exactly.
    pub fn has_attribute(&self, name: &str) -> bool {
        self.attribute_position(name).is_some()
    }

    /// Removes the attribute named `name`, returning its previous value (DOM
    /// `removeAttribute` semantics). HTML elements compare names ASCII
    /// case-insensitively; foreign elements compare exactly.
    pub fn remove_attribute(&mut self, name: &str) -> Option<String> {
        let position = self.attribute_position(name)?;
        Some(self.attributes.remove(position).value)
    }

    pub fn attribute_names(&self) -> Vec<String> {
        self.attributes
            .iter()
            .map(|attribute| attribute.local_name.clone())
            .collect()
    }

    /// Compares an attribute name against `name` the way the DOM does (#686).
    ///
    /// HTML elements treat attribute names ASCII case-insensitively for every operation
    /// (get/set/has/remove); foreign elements compare exactly.
    fn attribute_name_matches(&self, attribute_name: &str, name: &str) -> bool {
        if self.namespace == Namespace::Html {
            attribute_name.eq_ignore_ascii_case(name)
        } else {
            attribute_name == name
        }
    }

    /// Matches an attribute's qualified name against `name`.
    ///
    /// WHATWG DOM §4.9.2: `getAttribute`/`hasAttribute`/`removeAttribute` look up by
    /// qualified name (`prefix:localName` when a prefix is present, otherwise `localName`),
    /// independent of the attribute's namespace. HTML elements lowercase the whole
    /// qualified name before comparing (#686); foreign elements compare exactly.
    fn qualified_name_matches(&self, attribute: &Attribute, name: &str) -> bool {
        match &attribute.prefix {
            Some(prefix) => {
                let mut parts = name.splitn(2, ':');
                let given_prefix = parts.next().unwrap_or_default();
                let Some(given_local) = parts.next() else {
                    return false;
                };
                self.attribute_name_matches(prefix, given_prefix)
                    && self.attribute_name_matches(&attribute.local_name, given_local)
            }
            None => self.attribute_name_matches(&attribute.local_name, name),
        }
    }

    fn attribute_position(&self, name: &str) -> Option<usize> {
        self.attributes
            .iter()
            .position(|attribute| self.qualified_name_matches(attribute, name))
    }

    /// Looks up an attribute value by qualified name (`prefix:localName` for namespaced
    /// attributes), per WHATWG DOM §4.9.2.
    ///
    /// HTML elements match the name ASCII case-insensitively, like `has_attribute`,
    /// `remove_attribute` and `set_attribute` (#686).
    pub fn get_attribute(&self, name: &str) -> Option<&str> {
        self.attribute_position(name)
            .and_then(|position| self.attributes.get(position))
            .map(|attribute| attribute.value.as_str())
    }

    /// Sets an attribute if not already present (per HTML parser duplicate-attribute rules)
    /// or overwrites if `overwrite` is true.
    ///
    /// The "already present" test uses the same case rules as lookup, so `set_attribute("ID")`
    /// overwrites an existing `id` instead of introducing a duplicate (#686).
    pub fn set_attribute(&mut self, attr: Attribute, overwrite: bool) -> bool {
        let position = self.attributes.iter().position(|existing| {
            existing.namespace == attr.namespace
                && if attr.namespace == Namespace::None {
                    self.attribute_name_matches(&existing.local_name, &attr.local_name)
                } else {
                    existing.local_name == attr.local_name
                }
        });
        match position {
            Some(position) => {
                if overwrite {
                    if attr.value.len() > MAX_ATTRIBUTE_VALUE_BYTES {
                        return false;
                    }
                    self.attributes[position].value = attr.value;
                }
                false
            }
            None => {
                if self.attributes.len() >= MAX_ATTRIBUTES_PER_ELEMENT {
                    return false;
                }
                if attr.value.len() > MAX_ATTRIBUTE_VALUE_BYTES {
                    return false;
                }
                self.attributes.push(attr);
                true
            }
        }
    }
}

/// Discriminated union of DOM node payloads per WHATWG DOM §4.4.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NodeKind {
    Document,
    DocumentFragment,
    Doctype {
        name: String,
        public_id: String,
        system_id: String,
    },
    Element(ElementData),
    Text(String),
    Comment(String),
    ProcessingInstruction {
        target: String,
        data: String,
    },
}

/// A single DOM node stored contiguously inside `Document`.
///
/// The 5 tree links (`parent`, `first_child`, `last_child`, `prev_sibling`, `next_sibling`)
/// occupy exactly 20 bytes (`5 * 4` bytes) and allow `O(1)` splices without borrowing
/// conflicts. Each node also carries its 4-byte arena slot generation, used to reject
/// stale [`NodeId`] handles after a slot is freed and reused.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Node {
    pub id: NodeId,

    pub generation: u32,
    pub parent: Option<NodeId>,
    pub first_child: Option<NodeId>,
    pub last_child: Option<NodeId>,
    pub prev_sibling: Option<NodeId>,
    pub next_sibling: Option<NodeId>,
    pub kind: NodeKind,
}

impl Node {
    #[inline]
    pub fn as_element(&self) -> Option<&ElementData> {
        match &self.kind {
            NodeKind::Element(el) => Some(el),
            _ => None,
        }
    }

    #[inline]
    pub fn as_text(&self) -> Option<&str> {
        match &self.kind {
            NodeKind::Text(s) => Some(s.as_str()),
            _ => None,
        }
    }

    #[inline]
    pub fn as_element_mut(&mut self) -> Option<&mut ElementData> {
        match &mut self.kind {
            NodeKind::Element(el) => Some(el),
            _ => None,
        }
    }
}
