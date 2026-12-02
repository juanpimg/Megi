use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use crate::cli::Options;

pub type BenchFn = Box<dyn FnMut()>;

pub struct BenchEntry {
    pub name: &'static str,

    pub group: &'static str,

    pub detail: String,

    pub work: Option<(f64, &'static str)>,

    pub heavy: bool,

    pub run: BenchFn,
}

impl BenchEntry {
    pub fn new<F>(
        name: &'static str,
        group: &'static str,
        detail: impl Into<String>,
        run: F,
    ) -> Self
    where
        F: FnMut() + 'static,
    {
        Self {
            name,
            group,
            detail: detail.into(),
            work: None,
            heavy: false,
            run: Box::new(run),
        }
    }

    pub fn with_units(mut self, count: f64, unit: &'static str) -> Self {
        self.work = Some((count, unit));
        self
    }

    pub fn heavy(mut self) -> Self {
        self.heavy = true;
        self
    }
}

#[derive(Default)]
pub struct Suite {
    entries: Vec<BenchEntry>,
    skipped: Vec<(String, String)>,
}

impl Suite {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn add(&mut self, entry: BenchEntry) {
        self.entries.push(entry);
    }

    pub fn skip(&mut self, name: impl Into<String>, reason: impl Into<String>) {
        self.skipped.push((name.into(), reason.into()));
    }

    pub fn names(&self) -> Vec<&'static str> {
        self.entries.iter().map(|entry| entry.name).collect()
    }

    pub fn run(mut self, opts: &Options, setup_ms: f64) -> RunOutcome {
        let mut results = Vec::new();
        for entry in &mut self.entries {
            if let Some(filter) = &opts.filter
                && !entry.name.contains(filter.as_str())
                && !entry.group.contains(filter.as_str())
            {
                continue;
            }
            let iterations = if entry.heavy {
                opts.iterations.min(3)
            } else {
                opts.iterations
            };
            let warmup = if entry.heavy {
                opts.warmup.min(1)
            } else {
                opts.warmup
            };
            let (samples_ms, median_ms, min_ms) = measure(&mut entry.run, warmup, iterations);
            let throughput = entry.work.map(|(count, unit)| Throughput {
                count,
                unit,
                per_second: if median_ms > 0.0 {
                    count * 1000.0 / median_ms
                } else {
                    f64::INFINITY
                },
            });
            results.push(BenchResult {
                name: entry.name,
                group: entry.group,
                detail: entry.detail.clone(),
                iterations,
                median_ms,
                min_ms,
                samples_ms,
                throughput,
            });
        }
        let skipped = std::mem::take(&mut self.skipped);
        let skipped = match &opts.filter {
            Some(filter) => skipped
                .into_iter()
                .filter(|(name, _)| name.contains(filter.as_str()))
                .collect(),
            None => skipped,
        };
        let total_median_ms = results.iter().map(|result| result.median_ms).sum();
        RunOutcome {
            results,
            skipped,
            meta: Meta::capture(),
            setup_ms,
            total_median_ms,
            scale: opts.scale,
            iterations: opts.iterations,
            warmup: opts.warmup,
        }
    }
}

pub struct BenchResult {
    pub name: &'static str,
    pub group: &'static str,
    pub detail: String,
    pub iterations: usize,
    pub median_ms: f64,
    pub min_ms: f64,
    pub samples_ms: Vec<f64>,
    pub throughput: Option<Throughput>,
}

pub struct Throughput {
    pub count: f64,
    pub unit: &'static str,
    pub per_second: f64,
}

pub struct Meta {
    pub commit: String,

    pub dirty: Option<bool>,
    pub rustc: String,
    pub cpu: String,
    pub cores: usize,
    pub generated_unix_ms: u128,
}

impl Meta {
    fn capture() -> Self {
        let (commit, dirty) = git_state();
        Self {
            commit,
            dirty,
            rustc: rustc_version(),
            cpu: cpu_model(),
            cores: std::thread::available_parallelism()
                .map(|cores| cores.get())
                .unwrap_or(0),
            generated_unix_ms: SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|elapsed| elapsed.as_millis())
                .unwrap_or(0),
        }
    }
}

pub struct RunOutcome {
    pub results: Vec<BenchResult>,
    pub skipped: Vec<(String, String)>,
    pub meta: Meta,
    pub setup_ms: f64,
    pub total_median_ms: f64,
    pub scale: f64,
    pub iterations: usize,
    pub warmup: usize,
}

fn measure(run: &mut BenchFn, warmup: usize, iterations: usize) -> (Vec<f64>, f64, f64) {
    for _ in 0..warmup {
        run();
    }
    let mut samples = Vec::with_capacity(iterations);
    for _ in 0..iterations {
        let started = Instant::now();
        run();
        samples.push(started.elapsed().as_secs_f64() * 1000.0);
    }
    let median = median(&samples);
    let min = samples.iter().copied().fold(f64::INFINITY, f64::min);
    (samples, median, min)
}

fn median(samples: &[f64]) -> f64 {
    if samples.is_empty() {
        return 0.0;
    }
    let mut sorted = samples.to_vec();
    sorted.sort_by(f64::total_cmp);
    let middle = sorted.len() / 2;
    if sorted.len().is_multiple_of(2) {
        (sorted[middle - 1] + sorted[middle]) / 2.0
    } else {
        sorted[middle]
    }
}

pub fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .nth(2)
        .expect("crates/bench must live two levels below the workspace root")
        .to_path_buf()
}

fn git_state() -> (String, Option<bool>) {
    let root = workspace_root();
    let commit = Command::new("git")
        .arg("-C")
        .arg(&root)
        .args(["rev-parse", "--short", "HEAD"])
        .output()
        .ok()
        .filter(|output| output.status.success())
        .map(|output| String::from_utf8_lossy(&output.stdout).trim().to_owned())
        .filter(|commit| !commit.is_empty())
        .unwrap_or_else(|| "unknown".to_owned());
    (commit, git_dirty(&root))
}

fn git_dirty(root: &Path) -> Option<bool> {
    Command::new("git")
        .arg("-C")
        .arg(root)
        .args(["status", "--porcelain"])
        .output()
        .ok()
        .filter(|output| output.status.success())
        .map(|output| !output.stdout.is_empty())
}

fn rustc_version() -> String {
    env!("BENCH_RUSTC_VERSION").to_owned()
}

fn cpu_model() -> String {
    let Ok(contents) = std::fs::read_to_string("/proc/cpuinfo") else {
        return String::from("unknown");
    };
    for line in contents.lines() {
        if let Some((key, value)) = line.split_once(':')
            && key.trim().eq_ignore_ascii_case("model name")
        {
            return value.trim().to_owned();
        }
    }
    String::from("unknown")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn failed_git_status_is_unknown_not_clean() {
        let outside = std::env::temp_dir();
        assert_eq!(
            git_dirty(&outside),
            None,
            "a failing `git status` must not be reported as a clean worktree (#1463)"
        );
        assert!(git_dirty(&workspace_root()).is_some());
    }

    use super::median;

    #[test]
    fn median_handles_odd_and_even_samples() {
        assert_eq!(median(&[]), 0.0);
        assert_eq!(median(&[4.0]), 4.0);
        assert_eq!(median(&[3.0, 1.0, 2.0]), 2.0);
        assert_eq!(median(&[4.0, 1.0, 3.0, 2.0]), 2.5);
    }
}
