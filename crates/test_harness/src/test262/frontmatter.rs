//! Tight hand-written parser for the Test262 YAML frontmatter.
//!
//! Test262 metadata is a YAML subset embedded in a `/*--- ... ---*/` block
//! (INTERPRETING.md, "Metadata"). Only the keys the harness acts on are
//! interpreted -- `flags`, `features`, `includes`, `negative` and
//! `description` -- but every block is parsed uniformly, so unknown keys are
//! ignored instead of breaking the file.

/// Phase in which a `negative` test must fail (INTERPRETING.md, `negative`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NegativePhase {
    /// Parse the source text or check it for early errors.
    Parse,
    /// Resolve a module import.
    Resolution,
    /// Evaluate the test.
    Runtime,
    /// A phase this parser does not know; kept for an honest failure message.
    Unknown(String),
}

impl NegativePhase {
    fn from_str(value: &str) -> Self {
        match value {
            "parse" => Self::Parse,
            "resolution" => Self::Resolution,
            "runtime" => Self::Runtime,
            other => Self::Unknown(other.to_owned()),
        }
    }

    /// The phase name as written in the frontmatter.
    pub fn as_str(&self) -> &str {
        match self {
            Self::Parse => "parse",
            Self::Resolution => "resolution",
            Self::Runtime => "runtime",
            Self::Unknown(other) => other,
        }
    }
}

/// A `negative:` expectation: the test must throw `error_type` in `phase`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Negative {
    pub phase: NegativePhase,
    /// Constructor name the thrown error must match, e.g. `SyntaxError`.
    pub error_type: String,
}

/// Metadata the harness consumes. Lists keep source order and duplicates are
/// removed only by the consumers that care.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Metadata {
    pub description: String,
    pub flags: Vec<String>,
    pub features: Vec<String>,
    pub includes: Vec<String>,
    pub negative: Option<Negative>,
}

impl Metadata {
    /// Whether `flag` is declared.
    pub fn has_flag(&self, flag: &str) -> bool {
        self.flags.iter().any(|declared| declared == flag)
    }

    /// Parse the first `/*--- ... ---*/` block of `source`.
    ///
    /// A missing or unterminated block yields empty metadata: Test262 itself
    /// treats metadata as optional, and the caller reports the real failure
    /// when the test body does not behave.
    pub fn parse(source: &str) -> Self {
        let Some(start) = source.find("/*---") else {
            return Self::default();
        };
        let after = &source[start + "/*---".len()..];
        let block = match after.find("---*/") {
            Some(end) => &after[..end],
            None => after,
        };
        Self::from_block(block)
    }

    fn from_block(block: &str) -> Self {
        let mut metadata = Self::default();
        for (key, value) in entries(block) {
            match key.as_str() {
                "flags" => metadata.flags = parse_list(&value),
                "features" => metadata.features = parse_list(&value),
                "includes" => metadata.includes = parse_list(&value),
                "description" => metadata.description = first_line(&value),
                "negative" => metadata.negative = parse_negative(&value),
                _ => {}
            }
        }
        metadata
    }
}

/// One top-level key with its inline value plus every indented continuation line.
fn entries(block: &str) -> Vec<(String, String)> {
    let mut entries: Vec<(String, String)> = Vec::new();
    let mut current: Option<(String, Vec<String>)> = None;
    for line in block.lines() {
        let trimmed = line.trim_end();
        if trimmed.trim().is_empty() {
            if let Some((_, body)) = current.as_mut() {
                body.push(String::new());
            }
            continue;
        }
        let indented = trimmed.starts_with(' ') || trimmed.starts_with('\t');
        if !indented && let Some((key, rest)) = trimmed.split_once(':') {
            if let Some((key, body)) = current.take() {
                entries.push((key, body.join("\n")));
            }
            current = Some((key.trim().to_owned(), vec![rest.trim().to_owned()]));
            continue;
        }
        if let Some((_, body)) = current.as_mut() {
            body.push(trimmed.trim().to_owned());
        }
    }
    if let Some((key, body)) = current {
        entries.push((key, body.join("\n")));
    }
    entries
}

/// Parse an inline flow list (`[a, b]`) or a YAML block list (`- a` lines).
fn parse_list(value: &str) -> Vec<String> {
    let cleaned = value.replace(['[', ']'], " ");
    let mut items = Vec::new();
    for piece in cleaned.split(',') {
        for line in piece.lines() {
            let item = line.trim().trim_start_matches('-').trim();
            let item = strip_quotes(strip_comment(item));
            if !item.is_empty() {
                items.push(item.to_owned());
            }
        }
    }
    items
}

fn parse_negative(value: &str) -> Option<Negative> {
    let mut phase = None;
    let mut error_type = None;
    for line in value.lines() {
        let Some((key, rest)) = line.split_once(':') else {
            continue;
        };
        let rest = strip_quotes(rest.trim());
        match key.trim() {
            "phase" => phase = Some(NegativePhase::from_str(rest)),
            "type" => error_type = Some(rest.to_owned()),
            _ => {}
        }
    }
    Some(Negative {
        phase: phase?,
        error_type: error_type?,
    })
}

fn first_line(value: &str) -> String {
    value
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty() && !is_block_indicator(line))
        .unwrap_or_default()
        .to_owned()
}

/// `>` / `|` (with an optional chomping indicator) only announce a block scalar.
fn is_block_indicator(line: &str) -> bool {
    matches!(line, ">" | "|" | ">-" | "|-" | ">+" | "|+")
}

fn strip_quotes(value: &str) -> &str {
    let bytes = value.as_bytes();
    if bytes.len() >= 2
        && ((bytes[0] == b'"' && bytes[bytes.len() - 1] == b'"')
            || (bytes[0] == b'\'' && bytes[bytes.len() - 1] == b'\''))
    {
        &value[1..value.len() - 1]
    } else {
        value
    }
}

fn strip_comment(value: &str) -> &str {
    match value.find(" #") {
        Some(index) => &value[..index],
        None => value,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_inline_lists_and_negative_block() {
        let source = r#"// header
/*---
description: >
  A conditional expression cannot contain `in`.
flags: [noStrict]
features: [optional-chaining, Symbol]
includes: [propertyHelper.js, compareArray.js]
negative:
  phase: parse
  type: SyntaxError
---*/
$DONOTEVALUATE();
"#;
        let metadata = Metadata::parse(source);
        assert_eq!(metadata.flags, ["noStrict"]);
        assert_eq!(metadata.features, ["optional-chaining", "Symbol"]);
        assert_eq!(metadata.includes, ["propertyHelper.js", "compareArray.js"]);
        assert_eq!(
            metadata.description,
            "A conditional expression cannot contain `in`."
        );
        let negative = metadata.negative.expect("negative block");
        assert_eq!(negative.phase, NegativePhase::Parse);
        assert_eq!(negative.error_type, "SyntaxError");
    }

    #[test]
    fn parses_multiline_flow_list() {
        let source = "/*---\nflags: [module,\n        async]\n---*/\n";
        let metadata = Metadata::parse(source);
        assert_eq!(metadata.flags, ["module", "async"]);
    }

    #[test]
    fn parses_block_sequence_list() {
        let source = "/*---\nincludes:\n  - sta.js\n  - assert.js\n---*/\n";
        let metadata = Metadata::parse(source);
        assert_eq!(metadata.includes, ["sta.js", "assert.js"]);
    }

    #[test]
    fn ignores_unknown_keys_and_block_scalars() {
        let source = r#"/*---
esid: sec-example
info: |
  Something: with a colon
  and a second line.
flags: [async]
---*/
"#;
        let metadata = Metadata::parse(source);
        assert_eq!(metadata.flags, ["async"]);
        assert!(metadata.negative.is_none());
    }

    #[test]
    fn missing_frontmatter_is_empty() {
        let metadata = Metadata::parse("assert.sameValue(1, 1);");
        assert_eq!(metadata, Metadata::default());
    }

    #[test]
    fn unterminated_frontmatter_still_parses_the_prefix() {
        let metadata = Metadata::parse("/*---\nflags: [onlyStrict]\n");
        assert_eq!(metadata.flags, ["onlyStrict"]);
    }

    #[test]
    fn comments_and_quotes_are_stripped_from_list_items() {
        let metadata = Metadata::parse("/*---\nfeatures: ['Symbol', \"BigInt\" # note]\n---*/\n");
        assert_eq!(metadata.features, ["Symbol", "BigInt"]);
    }

    #[test]
    fn negative_requires_both_phase_and_type() {
        assert!(
            Metadata::parse("/*---\nnegative:\n  phase: runtime\n---*/\n")
                .negative
                .is_none()
        );
    }
}
