//! M5 TDD tests for macOS Seatbelt SBPL, Windows Low-Integrity/Job policies, and 3-OS matrix.

use std::path::PathBuf;

use megi_sandbox::{
    SandboxMode, build_macos_sbpl_profile, build_windows_policy, render_security_matrix,
};

#[test]
fn security_matrix_declares_enforced_across_linux_macos_and_windows() {
    assert_eq!(
        render_security_matrix(),
        "linux: enforced; macos: enforced; windows: enforced"
    );
    assert_eq!(SandboxMode::Enforced.as_str(), "enforced");
}

#[test]
fn macos_seatbelt_sbpl_grants_scratch_write_explicit_reads_and_blocks_network_by_default() {
    let scratch = PathBuf::from("/tmp/megi-slot-1");
    let read_doc = PathBuf::from("/tmp/megi-doc/index.html");

    let denied_net = build_macos_sbpl_profile(&scratch, false, std::slice::from_ref(&read_doc))
        .expect("valid sbpl");
    assert!(denied_net.contains("(version 1)"));
    assert!(denied_net.contains("(deny default)"));
    assert!(denied_net.contains("(allow file-write* (subpath \"/tmp/megi-slot-1\"))"));
    assert!(denied_net.contains("(allow file-read* (literal \"/tmp/megi-doc/index.html\"))"));
    assert!(denied_net.contains("(deny network*)"));
    assert!(!denied_net.contains("(allow network-outbound)"));

    let allowed_net = build_macos_sbpl_profile(&scratch, true, &[read_doc]).expect("net sbpl");
    assert!(allowed_net.contains("(allow network-outbound)"));

    // Path injection (quote or newline or NUL) must be rejected cleanly.
    let bad_path = PathBuf::from("/tmp/evil\") (allow file-write*");
    assert!(build_macos_sbpl_profile(&bad_path, false, &[]).is_err());
    let newline_path = PathBuf::from("/tmp/evil\n(allow default)");
    assert!(build_macos_sbpl_profile(&scratch, false, &[newline_path]).is_err());
}

#[test]
fn windows_policy_enforces_low_integrity_job_limits_and_path_sanitization() {
    let scratch = PathBuf::from("C:\\Users\\megi\\AppData\\Local\\Temp\\slot-1");
    let doc = PathBuf::from("C:\\Users\\megi\\Documents\\page.html");

    let isolated = build_windows_policy(&scratch, false, std::slice::from_ref(&doc))
        .expect("valid win policy");
    assert_eq!(isolated.integrity_level(), "S-1-16-4096");
    assert_eq!(isolated.active_process_limit(), 1);
    assert!(isolated.kill_on_job_close());
    assert!(!isolated.allow_network());
    assert_eq!(isolated.read_paths().len(), 1);

    let networked = build_windows_policy(&scratch, true, &[doc]).expect("win net policy");
    assert!(networked.allow_network());

    // Parent-dir traversal and NUL bytes must fail cleanly.
    let bad_traversal = PathBuf::from("C:\\Users\\..\\escape.html");
    assert!(build_windows_policy(&scratch, false, &[bad_traversal]).is_err());
    let bad_nul = PathBuf::from("/tmp/bad\0path");
    assert!(build_windows_policy(&bad_nul, false, &[]).is_err());
}
