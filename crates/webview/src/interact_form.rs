//! Form serialization (`GET`/`POST`), DOM snapshot encoding, and structured host UI events.
//!
//! Follows WHATWG HTML §4.10.21.3 / §4.10.22.3 for `application/x-www-form-urlencoded` encoding.

use megi_core::{Document, NodeId};
use megi_net::{Url, base64_encode};
use megi_render::{HostDomEvent, HostEventTarget, HostUiEventKind, LocationAction};

use crate::interact::{all_elements, find_ancestor_tag, input_type};

/// `(content_type, body)` payload for a `POST` form submission.
pub(crate) type FormPostBody = (String, Vec<u8>);

/// `(target_url, optional_post_body)` returned by [`build_form_submission`].
pub(crate) type FormSubmission = (String, Option<FormPostBody>);

/// Serializes a `<form>` into `(target_url, optional_post_body)` per WHATWG HTML §4.10.21.3.
pub(crate) fn build_form_submission(
    doc: &Document,
    form_id: NodeId,
    base_url: &str,
) -> Option<FormSubmission> {
    let form_el = doc.node(form_id).as_element()?;
    let action_owned = form_el.get_attribute("action").unwrap_or_default();
    let action = action_owned.trim();
    let method = form_el
        .get_attribute("method")
        .unwrap_or_else(|| "get".to_owned())
        .trim()
        .to_ascii_lowercase();

    let resolved_action = if action.is_empty() {
        base_url.to_owned()
    } else if let Ok(base) = Url::parse(base_url) {
        base.join(action)
            .map(|u| u.as_str().to_owned())
            .unwrap_or_else(|_| action.to_owned())
    } else {
        action.to_owned()
    };

    let mut pairs: Vec<(String, String)> = Vec::new();
    for id in all_elements(doc) {
        if find_ancestor_tag(doc, id, &["form"]) != Some(form_id) {
            continue;
        }
        let Some(el) = doc.node(id).as_element() else {
            continue;
        };
        if el.get_attribute("disabled").is_some() {
            continue;
        }
        let Some(name) = el.get_attribute("name").filter(|n| !n.is_empty()) else {
            continue;
        };
        match el.local_name.as_str() {
            "input" => {
                let ty = input_type(doc, id);
                if matches!(
                    ty.as_str(),
                    "submit" | "button" | "reset" | "file" | "image"
                ) {
                    continue;
                }
                if matches!(ty.as_str(), "checkbox" | "radio")
                    && el.get_attribute("checked").is_none()
                {
                    continue;
                }
                let val = el.get_attribute("value").unwrap_or_else(|| {
                    if matches!(ty.as_str(), "checkbox" | "radio") {
                        "on".to_owned()
                    } else {
                        String::new()
                    }
                });
                pairs.push((name.to_owned(), val));
            }
            "textarea" => {
                pairs.push((name.to_owned(), doc.text_content(id)));
            }
            "select" => {
                let mut selected_val = None;
                let mut first_val = None;
                for child in doc.children_ids(id) {
                    if let Some(opt) = doc.node(child).as_element()
                        && opt.local_name == "option"
                    {
                        let v = opt
                            .get_attribute("value")
                            .unwrap_or_else(|| doc.text_content(child));
                        if first_val.is_none() {
                            first_val = Some(v.clone());
                        }
                        if opt.get_attribute("selected").is_some() {
                            selected_val = Some(v);
                            break;
                        }
                    }
                }
                if let Some(val) = selected_val.or(first_val) {
                    pairs.push((name.to_owned(), val));
                }
            }
            _ => {}
        }
    }

    let encoded = form_urlencode(&pairs);
    if method == "post" {
        Some((
            resolved_action,
            Some((
                "application/x-www-form-urlencoded".to_owned(),
                encoded.into_bytes(),
            )),
        ))
    } else {
        let base_no_query = resolved_action
            .split('#')
            .next()
            .unwrap_or(&resolved_action)
            .split('?')
            .next()
            .unwrap_or(&resolved_action);
        let url = if encoded.is_empty() {
            base_no_query.to_owned()
        } else {
            format!("{base_no_query}?{encoded}")
        };
        Some((url, None))
    }
}

fn form_urlencode(pairs: &[(String, String)]) -> String {
    let mut out = String::new();
    for (idx, (k, v)) in pairs.iter().enumerate() {
        if idx > 0 {
            out.push('&');
        }
        push_urlencoded(&mut out, k);
        out.push('=');
        push_urlencoded(&mut out, v);
    }
    out
}

fn push_urlencoded(out: &mut String, s: &str) {
    for b in s.as_bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'*' => {
                out.push(*b as char);
            }
            b' ' => out.push('+'),
            _ => {
                use std::fmt::Write;
                let _ = write!(out, "%{b:02X}");
            }
        }
    }
}

pub(crate) fn snapshot_data_url(doc: &Document) -> String {
    let html = megi_html::serialize_html(doc);
    format!("data:text/html;base64,{}", base64_encode(html.as_bytes()))
}

pub(crate) fn simple_dom_event(event_type: &str, bubbles: bool) -> HostDomEvent {
    HostDomEvent {
        event_type: event_type.to_owned(),
        target: HostEventTarget::Focused,
        bubbles,
        cancelable: true,
        kind: HostUiEventKind::Simple,
    }
}

pub(crate) fn input_dom_event(data: Option<String>, input_type: &str) -> HostDomEvent {
    HostDomEvent {
        event_type: "input".to_owned(),
        target: HostEventTarget::Focused,
        bubbles: true,
        cancelable: false,
        kind: HostUiEventKind::Input {
            data,
            input_type: input_type.to_owned(),
        },
    }
}

pub(crate) fn keyboard_dom_event(
    key: &str,
    code: &str,
    ctrl_key: bool,
    shift_key: bool,
    alt_key: bool,
    meta_key: bool,
) -> HostDomEvent {
    HostDomEvent {
        event_type: "keydown".to_owned(),
        target: HostEventTarget::Focused,
        bubbles: true,
        cancelable: true,
        kind: HostUiEventKind::Keyboard {
            key: key.to_owned(),
            code: code.to_owned(),
            ctrl_key,
            shift_key,
            alt_key,
            meta_key,
            repeat: false,
        },
    }
}

pub(crate) fn resolve_location_action(
    actions: &[LocationAction],
    base_url: &str,
) -> Option<String> {
    let action = actions.last()?;
    match action {
        LocationAction::Assign(u) | LocationAction::Replace(u) => {
            if let Ok(base) = Url::parse(base_url) {
                base.join(u)
                    .map(|joined| joined.as_str().to_owned())
                    .ok()
                    .or_else(|| Some(u.clone()))
            } else {
                Some(u.clone())
            }
        }
        LocationAction::Reload => Some(base_url.to_owned()),
    }
}
