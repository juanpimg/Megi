//! Immediate `<meta http-equiv=refresh>` redirects.

use crate::WebFrame;

/// `(delay, url)` from a `<meta http-equiv=refresh content="...">` content attribute.
fn parse_refresh_content(content: &str) -> Option<(f64, &str)> {
    let (delay, rest) = content.split_once(';')?;
    let delay = delay.trim().parse::<f64>().ok()?;
    let rest = rest.trim();
    let lower = rest.to_ascii_lowercase();
    let url = if let Some(stripped) = lower.strip_prefix("url=") {
        &rest[rest.len() - stripped.len()..]
    } else {
        rest
    };
    let url = url.trim().trim_matches(|c| c == '\'' || c == '"').trim();
    (!url.is_empty()).then_some((delay, url))
}

/// Follows an immediate meta refresh in `frame` (HTML §4.2.5.3), resolving relative targets.
pub(crate) fn meta_refresh_target(frame: &WebFrame) -> Option<String> {
    let doc = &frame.document;
    for id in doc.descendants(doc.root()) {
        let Some(element) = doc.node(id).as_element() else {
            continue;
        };
        if !element.local_name.eq_ignore_ascii_case("meta")
            || !element
                .get_attribute("http-equiv")
                .is_some_and(|value| value.trim().eq_ignore_ascii_case("refresh"))
        {
            continue;
        }
        let content = element.get_attribute("content")?;
        let (delay, target) = parse_refresh_content(&content)?;
        if delay > 2.0 {
            continue;
        }
        return Some(
            megi_net::Url::parse(&frame.url)
                .ok()
                .and_then(|base| base.join(target).ok())
                .map_or_else(|| target.to_owned(), |url| url.as_str().to_owned()),
        );
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{WebView, WebViewOptions};
    use megi_net::base64_encode;

    #[test]
    fn content_parses_delay_and_quoted_url() {
        assert_eq!(
            parse_refresh_content("0; URL='https://example.com/x'"),
            Some((0.0, "https://example.com/x"))
        );
        assert_eq!(parse_refresh_content("1.5;url=/next"), Some((1.5, "/next")));
        assert_eq!(parse_refresh_content("0"), None);
        assert_eq!(parse_refresh_content("0; url="), None);
    }

    #[test]
    fn a_data_page_with_a_meta_refresh_lands_on_the_target() {
        let target = format!("data:text/html;base64,{}", base64_encode(b"<h1>AFTER</h1>"));
        let page_html =
            format!("<meta http-equiv=\"refresh\" content=\"0;url={target}\"><h1>BEFORE</h1>");
        let page = format!(
            "data:text/html;base64,{}",
            base64_encode(page_html.as_bytes())
        );
        let mut view =
            WebView::new(WebViewOptions::new(100, 100).expect("viewport")).expect("view");
        let frame = view.load(&page).expect("meta refresh load");
        assert_eq!(frame.url, target);
    }
}
