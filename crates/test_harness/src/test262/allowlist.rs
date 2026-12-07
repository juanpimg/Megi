//! Minimal reader for `tests/test262/allowlist.toml`.
//!
//! The file uses the same shape as the WPT allowlist: `[[allow]]` tables with
//! `key`, `test`, `subtest`, `status`, `reason`, `issue` and `spec`. The Rust
//! harness only needs `test`/`subtest` to decide whether a known failure is
//! documented; the Python gate validates the canonical key and the evidence
//! fields. A full TOML parser is intentionally not pulled in as a dependency.

use std::path::Path;

/// One documented known failure.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AllowEntry {
    pub test: String,
    pub subtest: String,
    pub status: String,
}

/// Read the allowlist; a missing file means an empty allowlist.
pub fn load(path: &Path) -> Result<Vec<AllowEntry>, String> {
    let text = match std::fs::read_to_string(path) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(format!("cannot read {}: {error}", path.display())),
    };
    parse(&text).map_err(|error| format!("{}: {error}", path.display()))
}

/// Parse the subset of TOML used by the allowlist.
pub fn parse(text: &str) -> Result<Vec<AllowEntry>, String> {
    let mut entries: Vec<AllowEntry> = Vec::new();
    for (index, line) in text.lines().enumerate() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if line == "[[allow]]" {
            entries.push(AllowEntry::default());
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            return Err(format!("line {}: expected key = value", index + 1));
        };
        let entry = entries
            .last_mut()
            .ok_or_else(|| format!("line {}: field outside [[allow]]", index + 1))?;
        let value = parse_string(value.trim())
            .ok_or_else(|| format!("line {}: expected a quoted string", index + 1))?;
        match key.trim() {
            "test" => entry.test = value,
            "subtest" => entry.subtest = value,
            "status" => entry.status = value,
            _ => {}
        }
    }
    Ok(entries)
}

fn parse_string(value: &str) -> Option<String> {
    let value = value.strip_prefix('"')?.strip_suffix('"')?;
    let mut out = String::with_capacity(value.len());
    let mut chars = value.chars();
    while let Some(ch) = chars.next() {
        if ch != '\\' {
            out.push(ch);
            continue;
        }
        match chars.next()? {
            'n' => out.push('\n'),
            't' => out.push('\t'),
            '"' => out.push('"'),
            '\\' => out.push('\\'),
            _ => return None,
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_allow_tables() {
        let text = r##"# comment
[[allow]]
key = "abc"
test = "tests/test262/tree/test/language/a.js"
subtest = "language/a.js"
status = "FAIL"
reason = "known"
issue = "#1"
spec = "sec-a"
"##;
        let entries = parse(text).expect("valid allowlist");
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].subtest, "language/a.js");
        assert_eq!(entries[0].status, "FAIL");
    }

    #[test]
    fn empty_text_is_an_empty_allowlist() {
        assert!(parse("# nothing\n").unwrap().is_empty());
    }

    #[test]
    fn field_outside_a_table_is_rejected() {
        assert!(parse("test = \"x\"\n").is_err());
    }

    #[test]
    fn unquoted_values_are_rejected() {
        assert!(parse("[[allow]]\ntest = nope\n").is_err());
    }

    #[test]
    fn escaped_strings_are_decoded() {
        assert_eq!(parse_string(r#""a\"b\\c""#), Some("a\"b\\c".to_owned()));
    }
}
