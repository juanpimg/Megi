//! Print the generic WPT component sections of `--summary`.
//!
//! Kept out of `run.rs` so that file stays under the architecture size limit.

use std::path::Path;

use super::{manifest, runner};

pub fn print_component_suites(root: &Path) -> Vec<String> {
    print_component_suites_at(root)
}

/// Failures from the real workspace's adopted WPT component suites.
pub fn component_failures_for_workspace() -> Vec<String> {
    print_component_suites(&crate::workspace_root())
}

pub fn print_component_suites_at(root: &Path) -> Vec<String> {
    // css/css-syntax is replayed by the specialized extractor; printing it here would
    // double-count the same 100 subtests in the generated WPT report.
    let mut failures = Vec::new();
    let dirs: Vec<String> = match manifest::adopted_dirs(root) {
        Ok(dirs) => dirs
            .into_iter()
            .filter(|dir| dir != "css/css-syntax")
            .collect(),
        Err(error) => {
            println!("WPT manifest: could not be read — {error}");
            return vec![format!("WPT manifest could not be read: {error}")];
        }
    };
    for dir in dirs {
        println!("--- WPT {dir} Suites (tests/wpt/{dir}) ---");
        match runner::run_wpt_dir(root, &dir) {
            Err(error) => {
                println!("{dir}: could not run — {error}");
                failures.push(format!("WPT {dir} could not run: {error}"));
            }
            Ok(results) => {
                let mut passed = 0usize;
                for result in &results {
                    let status = &result.status;
                    println!("  [{status}] {}", result.display_name());
                    if status == "PASS" {
                        passed += 1;
                    }
                    if status == "FAIL" {
                        println!("    message: {}", result.message);
                    }
                }
                println!("{dir} Total: {passed} / {} tests passed\n", results.len());
                if passed != results.len() {
                    failures.push(format!(
                        "WPT {dir}: {} failing subtests (allowlist is empty)",
                        results.len() - passed
                    ));
                }
            }
        }
    }
    failures
}
