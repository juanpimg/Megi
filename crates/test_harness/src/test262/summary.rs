//! Print the `--test262` summary consumed by `tools/test262_report.py` and
//! decide whether the full-harness gate may pass.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use super::allowlist::{self, AllowEntry};
use super::manifest;
use super::result::{CaseResult, Outcome};
use super::runner;
use super::tree::Tree;

/// Counts for one directory below `test/`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DirCount {
    pub dir: String,
    pub passed: usize,
    pub failed: usize,
    pub skipped: usize,
    pub errors: usize,
    pub timeouts: usize,
    pub total: usize,
}

/// One complete bounded or full run.
#[derive(Debug, Clone)]
pub struct SuiteRun {
    pub tree_root: PathBuf,
    pub results: Vec<CaseResult>,
    pub dirs: Vec<DirCount>,
}

impl SuiteRun {
    fn from_results(tree_root: PathBuf, results: Vec<CaseResult>) -> Self {
        let mut dirs: Vec<DirCount> = Vec::new();
        for result in &results {
            let dir = result
                .case
                .rsplit_once('/')
                .map(|(dir, _)| dir)
                .unwrap_or(".")
                .to_owned();
            let index = match dirs.iter().position(|count| count.dir == dir) {
                Some(index) => index,
                None => {
                    dirs.push(DirCount {
                        dir,
                        ..DirCount::default()
                    });
                    dirs.len() - 1
                }
            };
            let count = &mut dirs[index];
            count.total += 1;
            match result.outcome {
                Outcome::Pass => count.passed += 1,
                Outcome::Fail(_) => count.failed += 1,
                Outcome::Skip(_) => count.skipped += 1,
                Outcome::Error(_) => count.errors += 1,
                Outcome::Timeout(_) => count.timeouts += 1,
            }
        }
        dirs.sort_by(|a, b| a.dir.cmp(&b.dir));
        Self {
            tree_root,
            results,
            dirs,
        }
    }

    /// Total cases that ran.
    pub fn total(&self) -> usize {
        self.results.len()
    }

    /// Cases whose every variant passed.
    pub fn passed(&self) -> usize {
        self.count(|outcome| matches!(outcome, Outcome::Pass))
    }

    /// Cases skipped by a documented host/feature rule.
    pub fn skipped(&self) -> usize {
        self.count(|outcome| matches!(outcome, Outcome::Skip(_)))
    }

    /// Cases that did not pass and were not skipped.
    pub fn failed(&self) -> usize {
        self.results
            .iter()
            .filter(|result| !matches!(result.outcome, Outcome::Pass | Outcome::Skip(_)))
            .count()
    }

    fn count(&self, predicate: impl Fn(&Outcome) -> bool) -> usize {
        self.results
            .iter()
            .filter(|result| predicate(&result.outcome))
            .count()
    }

    /// One `[STATUS] path` line per case plus a total per directory.
    pub fn print(&self) {
        for dir in &self.dirs {
            println!(
                "--- Test262 {} Suites ({}) ---",
                dir.dir,
                self.tree_root.join("test").join(&dir.dir).display()
            );
            for result in self
                .results
                .iter()
                .filter(|result| dir_of(&result.case) == dir.dir)
            {
                let message = one_line(result.outcome.message());
                if message.is_empty() {
                    println!("  [{}] {}", result.outcome.label(), result.case);
                } else {
                    println!(
                        "  [{}] {} -- {message}",
                        result.outcome.label(),
                        result.case
                    );
                }
            }
            println!(
                "{} Total: {} / {} tests passed",
                dir.dir, dir.passed, dir.total
            );
            if dir.skipped > 0 {
                println!("{} Skipped: {}", dir.dir, dir.skipped);
            }
        }
        println!(
            "Test262 subset: {} / {} cases passed",
            self.passed(),
            self.total()
        );
        if self.failed() > 0 {
            println!("Test262 failures: {}", self.failed());
        }
        if self.skipped() > 0 {
            println!("Test262 skipped: {}", self.skipped());
        }
    }

    /// Gate failures: every non-pass, non-skip case absent from the allowlist.
    pub fn gate_failures(&self, allowlist: &[AllowEntry]) -> Vec<String> {
        let known: HashSet<&str> = allowlist
            .iter()
            .map(|entry| entry.subtest.as_str())
            .collect();
        self.results
            .iter()
            .filter(|result| {
                !matches!(result.outcome, Outcome::Pass | Outcome::Skip(_))
                    && !known.contains(result.case.as_str())
            })
            .map(|result| {
                format!(
                    "Test262 {}: {} ({})",
                    result.case,
                    result.outcome.label(),
                    one_line(result.outcome.message())
                )
            })
            .collect()
    }
}

fn dir_of(case: &str) -> &str {
    case.rsplit_once('/').map(|(dir, _)| dir).unwrap_or(".")
}

fn one_line(message: &str) -> String {
    message.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Run the vendored subset (`full == false`) or the whole checkout.
pub fn run_suite(
    root: &Path,
    full: bool,
    filter: Option<&str>,
    explicit: Option<&Path>,
) -> Result<SuiteRun, String> {
    let manifest = manifest::load(root)?;
    let tree = Tree::discover(root, explicit)?;
    let selectors = if full {
        vec![String::new()]
    } else {
        manifest.default_paths.clone()
    };
    let results = runner::run_paths(&tree, &selectors, filter)?;
    let tree_root = tree.root().to_path_buf();
    Ok(SuiteRun::from_results(tree_root, results))
}

/// Focused reporter for `megi-test-harness --test262 [--test262-full]`.
pub fn print_test262_suites(
    root: &Path,
    full: bool,
    filter: Option<&str>,
    explicit: Option<&Path>,
) {
    match run_suite(root, full, filter, explicit) {
        Ok(run) => run.print(),
        Err(error) => println!("test262: SKIP -- {error}"),
    }
}

/// Gate reporting for the real workspace root.
///
/// A missing checkout is a skip (the tree is external), but a broken manifest
/// or an unreadable vendored subset is a gate failure.
pub fn test262_failures_for_workspace() -> Vec<String> {
    let root = crate::workspace_root();
    if let Err(error) = Tree::discover(&root, None) {
        println!("test262: SKIP -- {error}");
        return Vec::new();
    }
    let run = match run_suite(&root, false, None, None) {
        Ok(run) => run,
        Err(error) => {
            println!("test262: FAIL -- {error}");
            return vec![error];
        }
    };
    run.print();
    let allowlist_path = manifest::test262_root(&root).join("allowlist.toml");
    let entries = match allowlist::load(&allowlist_path) {
        Ok(entries) => entries,
        Err(error) => return vec![error],
    };
    run.gate_failures(&entries)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn result(case: &str, outcome: Outcome) -> CaseResult {
        CaseResult {
            case: case.to_owned(),
            outcome,
        }
    }

    #[test]
    fn directory_counts_group_by_parent() {
        let run = SuiteRun::from_results(
            PathBuf::from("/tree"),
            vec![
                result("language/a/1.js", Outcome::Pass),
                result("language/a/2.js", Outcome::Fail("x".into())),
                result("language/a/3.js", Outcome::Skip("feature".into())),
                result("language/b/4.js", Outcome::Pass),
            ],
        );
        assert_eq!(run.total(), 4);
        assert_eq!(run.passed(), 2);
        assert_eq!(run.skipped(), 1);
        assert_eq!(run.failed(), 1);
        assert_eq!(run.dirs.len(), 2);
        assert_eq!(run.dirs[0].dir, "language/a");
        assert_eq!(run.dirs[0].total, 3);
        assert_eq!(run.dirs[0].passed, 1);
    }

    #[test]
    fn gate_reports_only_unallowlisted_non_passes() {
        let run = SuiteRun::from_results(
            PathBuf::from("/tree"),
            vec![
                result("a/pass.js", Outcome::Pass),
                result("a/skip.js", Outcome::Skip("host".into())),
                result("a/known.js", Outcome::Fail("known".into())),
                result("a/new.js", Outcome::Fail("new".into())),
            ],
        );
        let allowlist = vec![AllowEntry {
            test: "tests/test262/tree/test/a/known.js".to_owned(),
            subtest: "a/known.js".to_owned(),
            status: "FAIL".to_owned(),
        }];
        let failures = run.gate_failures(&allowlist);
        assert_eq!(failures.len(), 1);
        assert!(failures[0].contains("a/new.js"), "{failures:?}");
    }

    #[test]
    fn vendored_subset_runs_real_upstream_cases() {
        let root = crate::workspace_root();
        let run = run_suite(&root, false, Some("language/expressions/typeof"), None)
            .expect("vendored Test262 tree");
        assert_eq!(run.total(), 16, "typeof has 16 upstream cases");
        assert_eq!(run.passed(), 16, "all typeof cases pass");
    }

    #[test]
    fn vendored_async_case_completes_through_done() {
        let root = crate::workspace_root();
        let run = run_suite(
            &root,
            false,
            Some("optional-chain-async-square-brackets"),
            None,
        )
        .expect("vendored Test262 tree");
        assert_eq!(run.total(), 1, "exactly one async case selected");
        assert_eq!(run.passed(), 1, "async case completes via $DONE");
    }
}
