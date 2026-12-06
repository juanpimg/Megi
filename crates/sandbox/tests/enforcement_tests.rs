//! Real Linux enforcement of a [`SandboxPolicy`](megi_sandbox::SandboxPolicy).
//!
//! The parent re-execs this test binary with an exact filter; the child applies a
//! policy that grants one read path, then proves the granted file is readable and a
//! sibling file is not. This keeps the assertion on observable kernel behaviour
//! instead of on the rules we merely intended to install.

#![cfg(target_os = "linux")]

use std::path::PathBuf;
use std::process::Command;

const PROBE: &str = "MEGI_SANDBOX_ENFORCEMENT_PROBE";
const SCRATCH: &str = "MEGI_SANDBOX_ENFORCEMENT_SCRATCH";
const GRANTED: &str = "MEGI_SANDBOX_ENFORCEMENT_GRANTED";
const DENIED: &str = "MEGI_SANDBOX_ENFORCEMENT_DENIED";

/// Child side: inert unless the parent selects it through the environment.
#[test]
fn policy_probe() {
    if std::env::var_os(PROBE).is_none() {
        return;
    }
    let scratch = PathBuf::from(std::env::var_os(SCRATCH).expect("scratch path"));
    let granted = PathBuf::from(std::env::var_os(GRANTED).expect("granted path"));
    let denied = PathBuf::from(std::env::var_os(DENIED).expect("denied path"));

    let policy = megi_sandbox::SandboxPolicy::for_role(megi_sandbox::SandboxRole::Renderer)
        .read_write(&scratch)
        .read_only(&granted)
        .allow_network(false);
    let mode = megi_sandbox::apply_sandbox(&policy).expect("apply sandbox policy");

    let granted_ok = std::fs::read(&granted).is_ok();
    let denied_kind = std::fs::read(&denied)
        .expect_err("a path outside the policy must not be readable")
        .kind();
    std::fs::write(
        scratch.join("result.txt"),
        format!(
            "{}|{}|{}",
            mode.as_str(),
            granted_ok,
            denied_kind == std::io::ErrorKind::PermissionDenied
        ),
    )
    .expect("write probe result");
}

#[test]
fn policy_with_a_path_allows_reading_it_and_denies_another() {
    let base = std::env::temp_dir().join(format!("megi-sandbox-policy-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    let scratch = base.join("scratch");
    let outside = base.join("outside");
    std::fs::create_dir_all(&scratch).expect("create scratch");
    std::fs::create_dir_all(&outside).expect("create outside");

    let granted = outside.join("granted.txt");
    let denied = outside.join("denied.txt");
    std::fs::write(&granted, b"readable").expect("seed granted file");
    std::fs::write(&denied, b"secret").expect("seed denied file");

    let output = Command::new(std::env::current_exe().expect("test binary"))
        .args(["--exact", "policy_probe", "--nocapture"])
        .env(PROBE, "1")
        .env(SCRATCH, &scratch)
        .env(GRANTED, &granted)
        .env(DENIED, &denied)
        .output()
        .expect("spawn sandbox probe");
    assert!(
        output.status.success(),
        "probe failed: {}\n{}",
        output.status,
        String::from_utf8_lossy(&output.stderr)
    );

    let result = std::fs::read_to_string(scratch.join("result.txt")).expect("probe result file");
    let mut parts = result.trim().split('|');
    assert_eq!(parts.next(), Some("enforced"), "result: {result}");
    assert_eq!(
        parts.next(),
        Some("true"),
        "granted path must stay readable: {result}"
    );
    assert_eq!(
        parts.next(),
        Some("true"),
        "ungranted path must be denied: {result}"
    );

    let _ = std::fs::remove_dir_all(&base);
}
