//! WHATWG HTML §7.4.2 — `innerText` is *rendered* text, never an alias of `textContent`.
//!
//! > The `innerText` getter steps are: if this element is not being rendered, return the
//! > result of getting `textContent`; … return the result of running the rendered text
//! > collection steps.
//!
//! The rendered text collection needs the boxes the cascade produces (each element's
//! `display`, `visibility` and `white-space`). A JS-only runtime has no cascade, so the
//! fallback chain is: the engine's computed-style provider when one is installed
//! ([`crate::events::computed_pairs_for_node`]), otherwise the inline `style` declarations,
//! otherwise the UA defaults that HTML §15.3.1/§15.3.2 give for the element's name — the
//! block-level set and the hidden set mirrored from the repository's own default stylesheet
//! (`crates/css/src/user_agent/chunk1.rs`).
//!
//! Documented limits of this subset, by name: no `::before`/`::after` content, no list-item
//! markers, no `text-transform`, no `white-space-collapse`/`text-wrap-mode` interactions
//! beyond the four `white-space` keywords, no float/position reordering, no soft-wrap
//! insertion, and no anonymous-table-box synthesis (a `table-cell` starts a line, which is
//! the observable part). Everything quoted by the tests below is derived from those rules.

use super::*;

/// HTML §15.3.1/§15.3.2 defaults, mirroring the repository UA stylesheet: the element's
/// default `display` value, or `None` when the initial value (`inline`) applies.
fn ua_display(tag: &str) -> Option<&'static str> {
    match tag {
        // §15.3.2 `display: none` set.
        "head" | "link" | "meta" | "script" | "style" | "template" | "title" => Some("none"),
        "li" => Some("list-item"),
        "table" => Some("table"),
        "caption" => Some("table-caption"),
        "thead" => Some("table-header-group"),
        "tbody" => Some("table-row-group"),
        "tfoot" => Some("table-footer-group"),
        "tr" => Some("table-row"),
        "td" | "th" => Some("table-cell"),
        "colgroup" => Some("table-column-group"),
        "col" => Some("table-column"),
        // §15.3.1 block-level defaults.
        "html" | "body" | "div" | "p" | "blockquote" | "center" | "figure" | "figcaption"
        | "header" | "footer" | "nav" | "section" | "article" | "aside" | "main" | "h1" | "h2"
        | "h3" | "h4" | "h5" | "h6" | "ul" | "ol" | "dl" | "dt" | "dd" | "pre" | "address"
        | "hr" | "fieldset" | "form" | "legend" | "option" | "dialog" => Some("block"),
        _ => None,
    }
}

/// CSS (`display`): a block-level outer display type starts and ends a line; the inline and
/// `contents` values do not.
fn is_block_level(display: &str) -> bool {
    matches!(
        display,
        "block" | "flow-root" | "list-item" | "flex" | "grid"
    ) || display.starts_with("table")
}

fn preserves_spaces(white_space: &str) -> bool {
    matches!(white_space, "pre" | "pre-wrap" | "break-spaces")
}

fn preserves_newlines(white_space: &str) -> bool {
    matches!(
        white_space,
        "pre" | "pre-wrap" | "pre-line" | "break-spaces"
    )
}

/// Depth cap for the recursive walk: a hostile tree must not exhaust the JS stack. Deeper
/// subtrees are skipped, which is a limit of this subset and is named in the module docs.
const MAX_INNER_TEXT_DEPTH: u32 = 256;

/// What the walk needs from one node, copied out of the arena so the document borrow is not
/// held while the style of the node is resolved.
enum NodeShape {
    Text(String),
    Element {
        tag: String,
        hidden: bool,
        open: bool,
        children: Vec<NodeId>,
    },
    Container(Vec<NodeId>),
}

fn shape_of(node_id: NodeId, context: &mut Context) -> Option<NodeShape> {
    with_context_host(context, |host| {
        let document = &host.document;
        let node = document.try_node(node_id)?;
        if let Some(text) = node.as_text() {
            return Some(NodeShape::Text(text.to_string()));
        }
        let children: Vec<NodeId> = document.children(node_id).collect();
        match node.as_element() {
            Some(element) => Some(NodeShape::Element {
                tag: element.local_name.clone(),
                hidden: element.get_attribute("hidden").is_some(),
                open: element.get_attribute("open").is_some(),
                children,
            }),
            None => Some(NodeShape::Container(children)),
        }
    })
    .flatten()
}

/// The three properties the rendered text collection reads, resolved through the provider,
/// then the inline `style`, then the UA defaults.
fn style_triplet(
    node_id: NodeId,
    tag: &str,
    hidden: bool,
    open: bool,
    context: &mut Context,
) -> (String, String, String) {
    let pairs = crate::events::computed_pairs_for_node(node_id, context);
    let lookup = |name: &str| {
        pairs
            .iter()
            .find(|(property, _)| property == name)
            .map(|(_, value)| value.trim().to_ascii_lowercase())
    };
    // `[hidden]` and a closed `dialog` are `display: none !important` in the UA stylesheet,
    // so author declarations cannot bring them back (HTML §14.3, §15.3.2).
    let display = if hidden || (tag == "dialog" && !open) {
        "none".to_string()
    } else {
        lookup("display")
            .or_else(|| ua_display(tag).map(str::to_string))
            .unwrap_or_else(|| "inline".to_string())
    };
    let visibility = lookup("visibility").unwrap_or_else(|| "visible".to_string());
    let white_space = lookup("white-space").unwrap_or_else(|| "normal".to_string());
    (display, visibility, white_space)
}

fn parent_of(node_id: NodeId, context: &mut Context) -> Option<NodeId> {
    with_context_host(context, |host| host.document.try_node(node_id)?.parent).flatten()
}

/// HTML §7.4.2 step 1: "if this element is not being rendered, return `textContent`" —
/// which covers `display: none` on the element or on any ancestor.
fn is_rendered(node_id: NodeId, context: &mut Context) -> bool {
    let mut current = Some(node_id);
    while let Some(id) = current {
        if let Some(NodeShape::Element {
            tag, hidden, open, ..
        }) = shape_of(id, context)
        {
            let (display, visibility, _) = style_triplet(id, &tag, hidden, open, context);
            if display == "none" || visibility != "visible" {
                return false;
            }
        }
        current = parent_of(id, context);
    }
    true
}

/// Line accumulator for the rendered text collection: collapsible whitespace becomes a
/// single space, block boundaries and hard breaks end a line.
#[derive(Default)]
struct RenderedText {
    lines: Vec<String>,
    current: String,
    space_pending: bool,
    trailing_hard_break: bool,
}

impl RenderedText {
    fn flush(&mut self, trim: bool, force: bool) {
        if self.current.is_empty() && !force {
            self.space_pending = false;
            return;
        }
        let line = std::mem::take(&mut self.current);
        self.space_pending = false;
        self.lines.push(if trim {
            line.trim_end().to_string()
        } else {
            line
        });
    }

    /// A block boundary: closes the line only when it has content, so two stacked blocks do
    /// not emit an empty line between them.
    fn break_line(&mut self, trim: bool) {
        self.trailing_hard_break = false;
        self.flush(trim, false);
    }

    /// A `<br>` or a preserved newline: always closes the line, even when it is empty.
    fn hard_break(&mut self, trim: bool) {
        self.flush(trim, true);
        self.trailing_hard_break = true;
    }

    fn text(&mut self, data: &str, white_space: &str, trim: bool) {
        let preserve_spaces = preserves_spaces(white_space);
        let preserve_newlines = preserves_newlines(white_space);
        for ch in data.chars() {
            if preserve_spaces {
                if ch == '\n' && preserve_newlines {
                    self.hard_break(trim);
                } else {
                    self.current.push(ch);
                }
                continue;
            }
            if !ch.is_ascii_whitespace() {
                if self.space_pending {
                    self.current.push(' ');
                    self.space_pending = false;
                }
                self.current.push(ch);
                self.trailing_hard_break = false;
                continue;
            }
            if ch == '\n' && preserve_newlines {
                self.hard_break(trim);
            } else if !self.current.is_empty() {
                self.space_pending = true;
            }
        }
    }

    fn finish(mut self, trim: bool) -> String {
        if self.current.is_empty() && self.trailing_hard_break {
            self.lines.push(String::new());
        } else {
            self.flush(trim, false);
        }
        self.lines.join("\n")
    }
}

fn walk(
    node_id: NodeId,
    depth: u32,
    white_space: &str,
    visible: bool,
    out: &mut RenderedText,
    context: &mut Context,
) {
    if depth > MAX_INNER_TEXT_DEPTH {
        return;
    }
    match shape_of(node_id, context) {
        Some(NodeShape::Text(data)) => {
            if visible {
                out.text(&data, white_space, !preserves_spaces(white_space));
            }
        }
        Some(NodeShape::Container(children)) => {
            for child in children {
                walk(child, depth + 1, white_space, visible, out, context);
            }
        }
        Some(NodeShape::Element {
            tag,
            hidden,
            open,
            children,
        }) => {
            let (display, visibility, own_white_space) =
                style_triplet(node_id, &tag, hidden, open, context);
            // HTML §7.4.2: a box that is not rendered contributes nothing — not even the
            // line it would break.
            if display == "none" || visibility != "visible" || !visible {
                return;
            }
            let white_space = own_white_space.as_str();
            let trim = !preserves_spaces(white_space);
            let block = is_block_level(&display);
            if block {
                out.break_line(trim);
            }
            if tag == "br" {
                out.hard_break(trim);
            } else {
                for child in children {
                    walk(child, depth + 1, white_space, true, out, context);
                }
            }
            if block {
                out.break_line(trim);
            }
        }
        None => {}
    }
}

/// HTML §7.4.2 `innerText` getter.
pub(crate) fn node_inner_text_get(
    this: &JsValue,
    _args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    let node_id = this_node(this, context)?;
    if !is_rendered(node_id, context) {
        let text = with_context_host(context, |host| host.document.text_content(node_id))
            .unwrap_or_default();
        return Ok(JsValue::from(js_string!(text)));
    }
    let (tag, hidden, open, children) = match shape_of(node_id, context) {
        Some(NodeShape::Element {
            tag,
            hidden,
            open,
            children,
        }) => (tag, hidden, open, children),
        _ => {
            let text = with_context_host(context, |host| host.document.text_content(node_id))
                .unwrap_or_default();
            return Ok(JsValue::from(js_string!(text)));
        }
    };
    let (_, _, white_space) = style_triplet(node_id, &tag, hidden, open, context);
    let trim = !preserves_spaces(&white_space);
    let mut out = RenderedText::default();
    for child in children {
        walk(child, 1, &white_space, true, &mut out, context);
    }
    Ok(JsValue::from(js_string!(out.finish(trim))))
}

/// HTML §7.4.2 `innerText` setter: replace all with the given value, every U+000A becoming a
/// `<br>` element (`a\nb` → `a<br>b`), which is why `childNodes.length` grows by more than
/// one node.
pub(crate) fn node_inner_text_set(
    this: &JsValue,
    args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    let node_id = this_node(this, context)?;
    let value = arg_string(args, 0, context)?;
    let lines = value.split('\n').count();
    // `n` text nodes plus `n - 1` `<br>` elements.
    let extra = lines.saturating_mul(2).saturating_sub(1);
    let removed: Vec<NodeId> =
        with_context_host(context, |host| host.document.children(node_id).collect())
            .unwrap_or_default();
    let allocated = with_context_host(context, |host| {
        if host.document.len().saturating_add(extra) > host.max_dom_nodes {
            return None;
        }
        let mut created = Vec::with_capacity(extra);
        for (index, line) in value.split('\n').enumerate() {
            if index > 0 {
                created.push(
                    host.document
                        .create_element(Namespace::Html, "br", Vec::new()),
                );
            }
            created.push(host.document.create_text_node(line));
        }
        host.document.replace_all_children(node_id, &created).ok()?;
        Some(created)
    });
    match allocated {
        Some(Some(created)) => {
            note_child_list(node_id, &created, &removed, context);
            Ok(JsValue::undefined())
        }
        Some(None) => Err(js_error(format!(
            "QuotaExceededError: DOM node budget exceeded ({})",
            with_context_host(context, |host| host.max_dom_nodes).unwrap_or(0)
        ))),
        None => Err(js_error("no active JavaScript host")),
    }
}
