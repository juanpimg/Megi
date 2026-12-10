//! CSS font shorthand parsing for `document.fonts.check()` (CSS Fonts
//! §3.7, CSS Font Loading §3.4). Split from `dom_browser_apis` for the
//! per-file size cap.

/// Normalizes a family name for comparison: unquoted and
/// whitespace-collapsed, case preserved (providers match case-sensitively;
/// declared-family comparison lowercases separately).
pub(super) fn normalize_family(name: &str) -> String {
    let trimmed = name.trim();
    let unquoted = if trimmed.len() >= 2
        && ((trimmed.starts_with('"') && trimmed.ends_with('"'))
            || (trimmed.starts_with('\'') && trimmed.ends_with('\'')))
    {
        &trimmed[1..trimmed.len() - 1]
    } else {
        trimmed
    };
    unquoted.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Splits a font shorthand into its family list (CSS Fonts §3.7): tokens up
/// to and including the size token (a length/percentage or size keyword;
/// bare numbers are weights) are skipped, the rest is split on top-level
/// commas respecting quotes. Without a size token the whole input is the
/// family list (lenient fallback for bare family arguments).
pub(super) fn font_shorthand_families(spec: &str) -> Vec<String> {
    fn tokens(spec: &str) -> Vec<String> {
        let mut out = Vec::new();
        let mut current = String::new();
        let mut quote: Option<char> = None;
        for ch in spec.chars() {
            match quote {
                Some(q) => {
                    current.push(ch);
                    if ch == q {
                        quote = None;
                    }
                }
                None if ch == '"' || ch == '\'' => {
                    quote = Some(ch);
                    current.push(ch);
                }
                None if ch.is_whitespace() => {
                    if !current.is_empty() {
                        out.push(std::mem::take(&mut current));
                    }
                }
                None => current.push(ch),
            }
        }
        if !current.is_empty() {
            out.push(current);
        }
        out
    }
    fn is_size_token(token: &str) -> bool {
        let lower = token.to_ascii_lowercase();
        let head = lower.split('/').next().unwrap_or(&lower);
        matches!(
            head,
            "xx-small"
                | "x-small"
                | "small"
                | "medium"
                | "large"
                | "x-large"
                | "xx-large"
                | "smaller"
                | "larger"
        ) || (head
            .chars()
            .next()
            .is_some_and(|c| c.is_ascii_digit() || c == '.')
            && head.chars().any(|c| c.is_ascii_alphabetic() || c == '%'))
    }
    let toks = tokens(spec);
    let start = toks
        .iter()
        .position(|t| is_size_token(t))
        .map_or(0, |i| i + 1);
    let rest = toks[start..].join(" ");
    let mut families = Vec::new();
    let mut current = String::new();
    let mut quote: Option<char> = None;
    for ch in rest.chars().chain(std::iter::once(',')) {
        match quote {
            Some(q) => {
                current.push(ch);
                if ch == q {
                    quote = None;
                }
            }
            None if ch == '"' || ch == '\'' => {
                quote = Some(ch);
                current.push(ch);
            }
            None if ch == ',' => {
                let family = normalize_family(&current);
                if !family.is_empty() {
                    families.push(family);
                }
                current.clear();
            }
            None => current.push(ch),
        }
    }
    families
}
