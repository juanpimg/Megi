//! # Speculative preload scanning (WHATWG HTML §13.2.7, "The end")
//!
//! A lightweight pass over the token stream that discovers subresource URLs
//! (`<script src>`, `<link rel=stylesheet href>`, `<img src>`) while the main
//! parser is still running, so the host can start fetching them early. It never
//! builds DOM nodes: it drives its own [`Tokenizer`], tracks only the few pieces
//! of tree-construction state that change tokenization (`<template>` nesting and
//! the rawtext/RCDATA/script-data/plaintext switches), and suppresses duplicates.
//!
//! Resources inside `<template>` contents are not reported: template contents
//! are inert until the template is activated (WHATWG HTML §4.12.3).
//!
//! The scan is deliberately approximate: it does not track foreign content
//! (SVG/MathML) or `<noscript>` scripting modes, so its notion of markup can
//! differ from the tree builder; an unused preload hint is harmless.

use crate::fast_hash::FastSet;
use crate::tokenizer::{Token, Tokenizer, TokenizerConfig, TokenizerState};

/// Maximum number of subresources a single scan reports.
///
/// The scanner is speculative and disposable, so hostile input must not make it
/// accumulate URLs without bound: once this many distinct `(base, URL)` pairs
/// have been reported, further URLs are ignored (the scan still tokenizes to EOF
/// to keep `<template>`/rawtext state exact). 1024 is far above what real pages
/// reference before the parser itself reaches those tags.
pub const MAX_PRELOAD_RESOURCES: usize = 1024;

/// Maximum bytes kept for one discovered URL (or `<base href>` value).
///
/// The tokenizer already caps a single attribute value at
/// [`crate::tokenizer::MAX_TOKEN_BYTES`] (1 MiB); a preload scanner only needs
/// realistic URLs, so longer values (typically `data:` payloads) are dropped.
pub const MAX_PRELOAD_URL_BYTES: usize = 8 * 1024;

/// Kind of subresource discovered by [`PreloadScanner`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PreloadResourceKind {
    /// `<script src>`.
    Script,
    /// `<link rel=stylesheet href>`.
    Stylesheet,
    /// `<img src>`.
    Image,
}

/// A subresource discovered before the tree builder reached its element.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PreloadResource {
    /// What the URL is for.
    pub kind: PreloadResourceKind,
    /// URL exactly as written in the attribute, with surrounding ASCII
    /// whitespace trimmed (resolution is the host's job).
    pub url: String,
    /// `<base href>` in effect when the URL was discovered, if any.
    pub base_href: Option<String>,
    /// `<script crossorigin>` was present (ignored for stylesheets and images).
    pub crossorigin: bool,
}

/// Speculative scanner over an HTML document.
///
/// ```
/// use megi_html::{PreloadResourceKind, PreloadScanner};
///
/// let html = r#"<img src="a.png"><script src="app.js"></script>"#;
/// let found: Vec<_> = PreloadScanner::new(html).collect();
/// assert_eq!(found[0].kind, PreloadResourceKind::Image);
/// assert_eq!(found[1].url, "app.js");
/// ```
pub struct PreloadScanner {
    tokenizer: Tokenizer,
    template_depth: usize,
    base_href: Option<String>,
    base_seen: bool,
    seen: FastSet<(Option<String>, String)>,
    batch: Vec<Token>,
    finished: bool,
}

impl PreloadScanner {
    /// Creates a scanner over `input`.
    pub fn new(input: &str) -> Self {
        Self {
            tokenizer: Tokenizer::from_str_input(input, TokenizerConfig::default()),
            template_depth: 0,
            base_href: None,
            base_seen: false,
            seen: FastSet::default(),
            batch: Vec::new(),
            finished: false,
        }
    }

    /// `<base href>` in effect at the current scan position, if any.
    pub fn base_href(&self) -> Option<&str> {
        self.base_href.as_deref()
    }

    /// Advances the scan and returns the next discovered subresource.
    pub fn next_resource(&mut self) -> Option<PreloadResource> {
        if self.finished {
            return None;
        }
        loop {
            let before = self.tokenizer.tokens.len();
            self.tokenizer.step();
            if self.tokenizer.tokens.len() == before {
                continue;
            }
            // Reuse the batch buffer: one step can emit a whole character run.
            let mut batch = std::mem::take(&mut self.batch);
            batch.extend(self.tokenizer.tokens.drain(before..));
            let mut found = None;
            for token in batch.drain(..) {
                if matches!(token, Token::Eof) {
                    self.finished = true;
                    break;
                }
                let resource = self.handle_token(token);
                if found.is_none() {
                    found = resource;
                }
            }
            self.batch = batch;
            if self.finished || found.is_some() {
                return found;
            }
        }
    }

    fn handle_token(&mut self, token: Token) -> Option<PreloadResource> {
        match token {
            Token::StartTag {
                name, attributes, ..
            } => {
                if name == "template" {
                    self.template_depth = self.template_depth.saturating_add(1);
                }
                // Template contents are inert (§4.12.3): no resource and no base
                // element inside them has an effect. Rawtext switches still apply
                // so a `</template>` inside script/style data is not misread.
                let resource = if self.template_depth == 0 {
                    self.start_tag_resource(&name, &attributes)
                } else {
                    None
                };
                self.switch_text_state(&name);
                resource
            }
            Token::EndTag { name, .. } => {
                if name == "template" {
                    self.template_depth = self.template_depth.saturating_sub(1);
                }
                None
            }
            _ => None,
        }
    }

    fn start_tag_resource(
        &mut self,
        name: &str,
        attributes: &[(String, String)],
    ) -> Option<PreloadResource> {
        match name {
            // §4.2.4: only the first `<base href>` sets the document base URL.
            "base" => {
                if !self.base_seen
                    && let Some(href) = attribute(attributes, "href")
                {
                    self.base_seen = true;
                    let href = href.trim_ascii();
                    if !href.is_empty() && href.len() <= MAX_PRELOAD_URL_BYTES {
                        self.base_href = Some(href.to_owned());
                    }
                }
                None
            }
            "script" => attribute(attributes, "src").and_then(|src| {
                let explicit = attributes
                    .iter()
                    .any(|(attr_name, _)| attr_name.eq_ignore_ascii_case("crossorigin"));
                // Module scripts are fetched in CORS mode even without the attribute.
                let is_module = attributes.iter().any(|(attr_name, value)| {
                    attr_name.eq_ignore_ascii_case("type") && value.eq_ignore_ascii_case("module")
                });
                self.discover(PreloadResourceKind::Script, src, explicit || is_module)
            }),
            "link" => {
                let stylesheet = attributes.iter().any(|(attr_name, value)| {
                    attr_name.eq_ignore_ascii_case("rel")
                        && value
                            .split_ascii_whitespace()
                            .any(|token| token.eq_ignore_ascii_case("stylesheet"))
                });
                if stylesheet {
                    attribute(attributes, "href").and_then(|href| {
                        self.discover(PreloadResourceKind::Stylesheet, href, false)
                    })
                } else {
                    None
                }
            }
            "img" => attribute(attributes, "src")
                .and_then(|src| self.discover(PreloadResourceKind::Image, src, false)),
            _ => None,
        }
    }

    fn discover(
        &mut self,
        kind: PreloadResourceKind,
        url: &str,
        crossorigin: bool,
    ) -> Option<PreloadResource> {
        let url = url.trim_ascii();
        if url.is_empty()
            || url.len() > MAX_PRELOAD_URL_BYTES
            || self.seen.len() >= MAX_PRELOAD_RESOURCES
        {
            return None;
        }
        // The same relative URL under a different `<base>` is a different
        // absolute URL, so the base in effect is part of the identity. The CORS
        // mode is part of it too: it selects a different HTTP cache variant.
        let key = (self.base_href.clone(), format!("{crossorigin}:{url}"));
        if !self.seen.insert(key.clone()) {
            return None;
        }
        Some(PreloadResource {
            kind,
            url: url.to_owned(),
            base_href: key.0,
            crossorigin,
        })
    }

    /// Mirrors the tree builder's text-mode switches (§13.2.6.4.4, §13.2.6.4.7).
    fn switch_text_state(&mut self, name: &str) {
        self.tokenizer.state = match name {
            "script" => TokenizerState::ScriptData,
            "style" | "xmp" | "iframe" | "noembed" | "noframes" => TokenizerState::Rawtext,
            "title" | "textarea" => TokenizerState::Rcdata,
            "plaintext" => TokenizerState::Plaintext,
            _ => return,
        };
    }
}

/// First attribute with `name`, ASCII case-insensitively (the tokenizer already
/// lowercases attribute names; this keeps the scanner correct if that changes).
fn attribute<'a>(attributes: &'a [(String, String)], name: &str) -> Option<&'a str> {
    attributes
        .iter()
        .find(|(attr_name, _)| attr_name.eq_ignore_ascii_case(name))
        .map(|(_, value)| value.as_str())
}

impl Iterator for PreloadScanner {
    type Item = PreloadResource;

    fn next(&mut self) -> Option<Self::Item> {
        self.next_resource()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{parse_document, serialize_dom_for_test};

    fn scan(html: &str) -> Vec<PreloadResource> {
        PreloadScanner::new(html).collect()
    }

    #[test]
    fn discovers_script_stylesheet_and_image() {
        let found = scan(
            r#"<script src="a.js"></script><link rel="stylesheet" href="s.css"><img src="i.png">"#,
        );
        assert_eq!(found.len(), 3);
        assert_eq!(found[0].kind, PreloadResourceKind::Script);
        assert_eq!(found[0].url, "a.js");
        assert_eq!(found[1].kind, PreloadResourceKind::Stylesheet);
        assert_eq!(found[1].url, "s.css");
        assert_eq!(found[2].kind, PreloadResourceKind::Image);
        assert_eq!(found[2].url, "i.png");
    }

    #[test]
    fn base_href_applies_to_later_resources_and_first_base_wins() {
        let found = scan(
            r#"<img src="early.png"><base href=" /assets/ "><base href="/ignored/"><img src="late.png">"#,
        );
        assert_eq!(found.len(), 2);
        assert_eq!(found[0].base_href, None);
        assert_eq!(found[1].url, "late.png");
        assert_eq!(found[1].base_href.as_deref(), Some("/assets/"));
    }

    #[test]
    fn template_contents_are_not_preloaded() {
        let found = scan(
            r#"<template><img src="t.png"><script src="t.js"></script><base href="/t/"><template><link rel="stylesheet" href="n.css"></template></template><img src="a.png">"#,
        );
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].url, "a.png");
        assert_eq!(found[0].base_href, None);
    }

    #[test]
    fn script_data_is_not_scanned() {
        let found = scan(
            r#"<script>var s = "<img src='x.png'>";</script><img src="a.png"><script><template>"</template>"</script><img src="b.png">"#,
        );
        let urls: Vec<_> = found.iter().map(|r| r.url.as_str()).collect();
        assert_eq!(urls, ["a.png", "b.png"]);
    }

    #[test]
    fn style_raw_text_is_not_scanned() {
        let found = scan(r#"<style><img src="x.png"></style><img src="a.png">"#);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].url, "a.png");
    }

    #[test]
    fn rcdata_title_and_textarea_are_not_scanned() {
        let found = scan(
            r#"<title><img src="x.png"></title><textarea><img src="y.png"></textarea><img src="a.png">"#,
        );
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].url, "a.png");
    }

    #[test]
    fn duplicate_urls_are_emitted_once() {
        let found = scan(
            r#"<img src="a.png"><img src="a.png"><script src="a.png"></script><link rel="stylesheet" href="a.png">"#,
        );
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].kind, PreloadResourceKind::Image);
    }

    #[test]
    fn attribute_names_are_case_insensitive() {
        let found = scan(
            r#"<IMG SRC="A.png"><LINK REL="StyleSheet" HREF="S.CSS"><SCRIPT SRC="A.JS"></SCRIPT>"#,
        );
        let pairs: Vec<_> = found.iter().map(|r| (r.kind, r.url.as_str())).collect();
        assert_eq!(
            pairs,
            [
                (PreloadResourceKind::Image, "A.png"),
                (PreloadResourceKind::Stylesheet, "S.CSS"),
                (PreloadResourceKind::Script, "A.JS"),
            ]
        );
    }

    #[test]
    fn stylesheet_rel_is_a_case_insensitive_token_list() {
        let found = scan(
            r#"<link rel="alternate StyleSheet" href="s.css"><link rel="icon" href="i.png"><link rel="stylesheet">"#,
        );
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].url, "s.css");
    }

    #[test]
    fn comments_and_empty_urls_are_ignored() {
        let found =
            scan(r#"<!-- <img src="c.png"> --><img src=""><img src="  "><img src="a.png">"#);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].url, "a.png");
    }

    #[test]
    fn plaintext_swallows_the_rest() {
        let found = scan(r#"<plaintext><img src="x.png">"#);
        assert!(found.is_empty());
    }

    #[test]
    fn resource_cap_bounds_memory() {
        let mut html = String::new();
        for index in 0..MAX_PRELOAD_RESOURCES + 10 {
            html.push_str(&format!("<img src=\"{index}.png\">"));
        }
        let found = scan(&html);
        assert_eq!(found.len(), MAX_PRELOAD_RESOURCES);
        assert_eq!(found[0].url, "0.png");
        assert_eq!(
            found[MAX_PRELOAD_RESOURCES - 1].url,
            format!("{}.png", MAX_PRELOAD_RESOURCES - 1)
        );
    }

    #[test]
    fn oversized_urls_are_skipped() {
        let long = "x".repeat(MAX_PRELOAD_URL_BYTES + 1);
        let html = format!(r#"<img src="{long}"><img src="a.png">"#);
        let found = scan(&html);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].url, "a.png");
    }

    #[test]
    fn scanning_does_not_mutate_a_document() {
        let html = r#"<template><img src="t.png"></template><img src="a.png">"#;
        let doc = parse_document(html, false);
        let before = serialize_dom_for_test(&doc);
        let found = scan(html);
        assert_eq!(found.len(), 1);
        assert_eq!(serialize_dom_for_test(&doc), before);
    }
}
