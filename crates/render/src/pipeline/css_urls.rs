//! Rewrites relative `url(...)` references in an external stylesheet against its URL.
//!
//! CSS Values 4 §4.3 / CSS Syntax: relative URLs in a style sheet resolve against the
//! stylesheet's own URL, not the document. Megi used to store the authored `url(...)` and
//! resolve it later against the document base, so `background: url(archlogo.svg)` from
//! `/static/style.css` requested `/archlogo.svg` (404). This pass absolutizes only real
//! `url(...)` tokens, leaving strings, comments, `data:` URLs and absolute URLs untouched.

use megi_net::Url;

/// Returns `text` with relative `url(...)` references resolved against `base`.
pub(crate) fn absolutize_css_urls(text: &str, base: &Url) -> String {
    let mut out = String::with_capacity(text.len());
    let mut index = 0usize;
    let mut previous_is_ident = false;
    while index < text.len() {
        let rest = &text[index..];
        if rest.starts_with("/*") {
            let end = rest
                .find("*/")
                .map_or(text.len(), |offset| index + offset + 2);
            out.push_str(&text[index..end]);
            index = end;
            previous_is_ident = false;
            continue;
        }
        let Some(ch) = rest.chars().next() else {
            break;
        };
        if ch == '\'' || ch == '"' {
            let end = string_end(text, index, ch);
            out.push_str(&text[index..end]);
            index = end;
            previous_is_ident = false;
            continue;
        }
        if !previous_is_ident
            && rest
                .as_bytes()
                .get(..4)
                .is_some_and(|prefix| prefix.eq_ignore_ascii_case(b"url("))
            && let Some((end, replacement)) = rewrite_url(text, index, base)
        {
            out.push_str(&replacement);
            index = end;
            previous_is_ident = false;
            continue;
        }
        out.push(ch);
        index += ch.len_utf8();
        previous_is_ident = ch.is_ascii_alphanumeric() || ch == '-' || ch == '_';
    }
    out
}

/// End offset (exclusive) of a quoted CSS string starting at `start` (which holds `quote`).
fn string_end(text: &str, start: usize, quote: char) -> usize {
    let mut index = start + quote.len_utf8();
    while index < text.len() {
        let Some(ch) = text[index..].chars().next() else {
            break;
        };
        index += ch.len_utf8();
        if ch == '\\' {
            if let Some(escaped) = text[index..].chars().next() {
                index += escaped.len_utf8();
            }
        } else if ch == quote {
            break;
        }
    }
    index
}

/// Detects `url(...)` at `start` and returns its end plus the rewritten token.
fn rewrite_url(text: &str, start: usize, base: &Url) -> Option<(usize, String)> {
    let mut index = start + 4; // past `url(`
    index = skip_whitespace(text, index);
    let (raw, end) = if let Some(quote) = text[index..]
        .chars()
        .next()
        .filter(|c| *c == '\'' || *c == '"')
    {
        let value_start = index + quote.len_utf8();
        let value_end = string_end(text, index, quote);
        if value_end <= value_start || !text[value_end - 1..].starts_with(quote) {
            return None;
        }
        let raw = text[value_start..value_end - quote.len_utf8()].trim();
        let after = skip_whitespace(text, value_end);
        if !text[after..].starts_with(')') {
            return None;
        }
        (raw, after + 1)
    } else {
        let close = text[index..].find(')')? + index;
        (text[index..close].trim(), close + 1)
    };
    if raw.is_empty() || raw.starts_with('#') || Url::parse(raw).is_ok() {
        return None;
    }
    let resolved = base.join(raw).ok()?;
    let mut escaped = String::with_capacity(resolved.as_str().len());
    for ch in resolved.as_str().chars() {
        if ch == '\\' || ch == '"' {
            escaped.push('\\');
        }
        escaped.push(ch);
    }
    Some((end, format!("url(\"{escaped}\")")))
}

fn skip_whitespace(text: &str, mut index: usize) -> usize {
    while index < text.len() {
        let Some(ch) = text[index..].chars().next() else {
            break;
        };
        if !ch.is_ascii_whitespace() {
            break;
        }
        index += ch.len_utf8();
    }
    index
}

#[cfg(test)]
mod tests {
    use super::*;

    fn base() -> Url {
        Url::parse("https://example.com/static/css/site.css").expect("url")
    }

    #[test]
    fn rewrites_relative_urls_against_the_stylesheet() {
        let css = "a{background:url(logo.svg)} b{background-image:url('../img/x.png')}";
        let out = absolutize_css_urls(css, &base());
        assert!(
            out.contains("url(\"https://example.com/static/css/logo.svg\")"),
            "{out}"
        );
        assert!(
            out.contains("url(\"https://example.com/static/img/x.png\")"),
            "{out}"
        );
    }

    #[test]
    fn leaves_strings_comments_absolute_and_data_urls_alone() {
        let css = "a{content:\"url(rel.svg)\"}/* url(rel.svg) */b{background:url(https://cdn/x.png)}c{background:url(data:image/png;base64,AA)}";
        let out = absolutize_css_urls(css, &base());
        assert!(out.contains("content:\"url(rel.svg)\""), "{out}");
        assert!(out.contains("/* url(rel.svg) */"), "{out}");
        assert!(out.contains("url(https://cdn/x.png)"), "{out}");
        assert!(out.contains("url(data:image/png;base64,AA)"), "{out}");
    }

    #[test]
    fn multibyte_characters_do_not_split_the_url_probe() {
        // U+200F RIGHT-TO-LEFT MARK is three bytes long; probing the next four bytes for
        // `url(` used to slice through the middle of it and panic with
        // `end byte index 4 is not a char boundary` (iana.org stylesheet).
        let css = "a{color:red};;\u{200f}b{background:url(logo.svg)}";
        let out = absolutize_css_urls(css, &base());
        assert!(out.contains('\u{200f}'), "{out}");
        assert!(
            out.contains("url(\"https://example.com/static/css/logo.svg\")"),
            "{out}"
        );
    }

    #[test]
    fn quoted_relative_urls_are_rewritten() {
        let out = absolutize_css_urls("a{background:url(\"logo.svg\")}", &base());
        assert!(
            out.contains("url(\"https://example.com/static/css/logo.svg\")"),
            "{out}"
        );
    }

    #[test]
    fn a_unicode_character_before_url_does_not_split_inside_utf8() {
        // rust-lang.org ships a CSS string with U+201C before a url(); slicing the first
        // four bytes unconditionally panicked on a non-ASCII char boundary.
        let css = "a{content:\u{201c}url(rel.svg)\u{201d}}";
        let out = absolutize_css_urls(css, &base());
        assert!(
            out.contains("url(\"https://example.com/static/css/rel.svg\")"),
            "{out}"
        );
        assert!(out.starts_with("a{content:\u{201c}"), "{out}");
        fn non_ascii_text_before_a_url_does_not_split_a_character() {
            // U+201C is three bytes and U+00F1 two, so a four-byte probe lands inside U+00F1.
            // Slicing `&rest[..4]` panicked exactly like this on `www.rust-lang.org`.
            let css = "a{font-family:\u{201c}\u{f1}\u{201d}}b{background:url(tile.png)}";
            let out = absolutize_css_urls(css, &base());
            assert!(
                out.contains("url(\"https://example.com/static/css/tile.png\")"),
                "{out}"
            );
            assert!(out.contains('\u{201c}'), "{out}");
        }
    }
}
