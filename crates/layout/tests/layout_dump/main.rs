//! `.megi-layout-dump` fixture harness (layout-tree golden tests).
//!
//! Each case is a directory under `cases/` holding an `input.html` and an
//! `expected.txt` dump of the laid-out box tree. The runner parses the HTML,
//! resolves the embedded `<style>` sheets, lays the document out and compares
//! the dump with the expected file.
//!
//! Rebaseline (rewrites every `expected.txt`):
//!
//! ```text
//! MEGI_REBASELINE=1 cargo test -p megi-layout --test layout_dump
//! ```
//!
//! Determinism: fixed 800x600 viewport, bundled DejaVu fonts through
//! [`FontTextMeasurer::bundled`], no network access, no system fonts.

mod dump;

use std::fs;
use std::path::{Path, PathBuf};

use megi_core::{Document, Namespace};
use megi_css::resolve_document_styles_with_viewport;
use megi_layout::{FontTextMeasurer, Rect, layout_document_with_measurer};

use dump::dump_layout_tree;

/// Fixed viewport for every dump case (CSS 2.2 §10.1 initial containing block).
fn viewport() -> Rect {
    Rect::new(0.0, 0.0, 800.0, 600.0)
}

/// Cases the harness must keep: one per layout feature this suite protects.
const REQUIRED_CASES: [&str; 8] = [
    "absolute",
    "block",
    "flex",
    "float",
    "grid",
    "inline",
    "margin_collapse",
    "table",
];

fn cases_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/layout_dump/cases")
}

fn case_names() -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(cases_dir())
        .expect("layout_dump cases directory")
        .map(|entry| {
            entry
                .expect("readable case entry")
                .file_name()
                .into_string()
                .expect("utf-8 case name")
        })
        .filter(|name| !name.starts_with('.'))
        .collect();
    names.sort();
    names
}

/// Concatenates the text of every `<style>` element in document order.
///
/// `megi_css::resolve_document_styles` takes author CSS as a string; the DOM
/// layer has no collector of its own, and `paint`'s helper is off-limits here
/// (layout must not depend on paint), so the test keeps its own three-line walk.
fn collect_style_text(doc: &Document) -> String {
    let mut css = String::new();
    let mut stack = vec![doc.root()];
    while let Some(id) = stack.pop() {
        if let Some(element) = doc.node(id).as_element()
            && element.namespace == Namespace::Html
            && element.local_name == "style"
        {
            for child in doc.children(id) {
                if let Some(text) = doc.node(child).as_text() {
                    css.push_str(&text);
                    css.push('\n');
                }
            }
        }
        let children: Vec<_> = doc.children(id).collect();
        for child in children.into_iter().rev() {
            stack.push(child);
        }
    }
    css
}

/// Parses, styles and lays out one `input.html`, returning its dump.
fn render_case(input: &str) -> String {
    let doc = megi_html::parse_document(input, false);
    let css = collect_style_text(&doc);
    let author_css = if css.trim().is_empty() {
        None
    } else {
        Some(css.as_str())
    };
    let viewport = viewport();
    let styles =
        resolve_document_styles_with_viewport(&doc, author_css, viewport.width, viewport.height);
    let measurer = FontTextMeasurer::bundled().expect("bundled fonts");
    let root = layout_document_with_measurer(&doc, &styles, viewport, &measurer)
        .expect("document must generate a layout tree");
    dump_layout_tree(&doc, &root, viewport)
}

/// First differing line between the expected and actual dumps.
fn first_difference(expected: &str, actual: &str) -> String {
    for (index, (expected_line, actual_line)) in expected.lines().zip(actual.lines()).enumerate() {
        if expected_line != actual_line {
            return format!(
                "first difference at line {}:\n  expected: {expected_line}\n  actual:   {actual_line}",
                index + 1
            );
        }
    }
    format!(
        "line count differs: expected {}, actual {}",
        expected.lines().count(),
        actual.lines().count()
    )
}

#[test]
fn layout_dump_cases_match_expected() {
    let rebaseline = std::env::var("MEGI_REBASELINE").is_ok_and(|value| value == "1");
    let mut failures = Vec::new();
    let mut rebaselined = 0usize;

    for name in case_names() {
        let dir = cases_dir().join(&name);
        let input_path = dir.join("input.html");
        let expected_path = dir.join("expected.txt");
        let input = fs::read_to_string(&input_path).unwrap_or_else(|error| {
            panic!(
                "case `{name}`: cannot read {}: {error}",
                input_path.display()
            )
        });
        let actual = render_case(&input);

        if rebaseline {
            fs::write(&expected_path, &actual).unwrap_or_else(|error| {
                panic!(
                    "case `{name}`: cannot write {}: {error}",
                    expected_path.display()
                )
            });
            rebaselined += 1;
            continue;
        }

        let expected = fs::read_to_string(&expected_path).unwrap_or_else(|error| {
            panic!(
                "case `{name}`: cannot read {} ({error}); run MEGI_REBASELINE=1 to create it",
                expected_path.display()
            )
        });
        if actual != expected {
            failures.push(format!(
                "case `{name}`: dump differs ({}); rebaseline with MEGI_REBASELINE=1\n{}",
                expected_path.display(),
                first_difference(&expected, &actual)
            ));
        }
    }

    if rebaseline {
        eprintln!("rebaselined {rebaselined} layout-dump case(s)");
        return;
    }
    assert!(
        failures.is_empty(),
        "{} layout-dump case(s) failed:\n\n{}",
        failures.len(),
        failures.join("\n\n")
    );
}

#[test]
fn required_cases_are_present() {
    let names = case_names();
    for required in REQUIRED_CASES {
        assert!(
            names.iter().any(|name| name == required),
            "missing layout-dump case `{required}` under {} (have: {names:?})",
            cases_dir().display()
        );
    }
}
