//! Sandbox policy tests: one `SandboxPolicy` is built by the launcher and read
//! back by the helper, and per-OS descriptors are rendered from that same value.

use std::ffi::OsString;
use std::path::PathBuf;

use megi_sandbox::{
    PlatformLaunch, SandboxCapabilities, SandboxMode, SandboxPolicy, SandboxRole,
    build_macos_sbpl_profile, build_windows_policy, render_security_matrix,
};

#[test]
fn security_matrix_reports_macos_and_windows_unsupported_until_measured() {
    // The production gate has a measured runner only for Linux; the other two
    // platforms must not be advertised as enforced before their gates run.
    assert_eq!(
        render_security_matrix(),
        "linux: enforced; macos: unsupported; windows: unsupported"
    );
    assert_eq!(SandboxMode::Enforced.as_str(), "enforced");
}

#[test]
fn role_defaults_are_conservative_and_distinct() {
    let renderer = SandboxPolicy::for_role(SandboxRole::Renderer);
    assert_eq!(renderer.role(), SandboxRole::Renderer);
    assert!(!renderer.allows_network());
    assert!(
        renderer
            .capabilities()
            .contains(SandboxCapabilities::EXECUTE)
    );
    assert!(renderer.read_paths().is_empty());
    assert!(renderer.write_paths().is_empty());

    let network = SandboxPolicy::for_role(SandboxRole::NetworkService);
    assert!(network.allows_network());
    assert!(
        !network
            .capabilities()
            .contains(SandboxCapabilities::EXECUTE)
    );

    let image = SandboxPolicy::for_role(SandboxRole::ImageDecoder);
    assert!(!image.allows_network());
    assert!(!image.capabilities().contains(SandboxCapabilities::EXECUTE));

    assert_eq!(SandboxPolicy::default(), renderer);
}

#[test]
fn builder_accumulates_owned_paths_and_capabilities() {
    let policy = SandboxPolicy::for_role(SandboxRole::Renderer)
        .read_only("/docs/index.html")
        .read_only("/docs/site.css")
        .read_write("/tmp/megi-slot")
        .allow_network(true)
        .with_capability(SandboxCapabilities::SYSCTL_READ);

    assert_eq!(
        policy.read_paths(),
        &[
            PathBuf::from("/docs/index.html"),
            PathBuf::from("/docs/site.css")
        ]
    );
    assert_eq!(policy.write_paths(), &[PathBuf::from("/tmp/megi-slot")]);
    assert!(policy.allows_network());
    assert!(
        policy
            .capabilities()
            .contains(SandboxCapabilities::SYSCTL_READ)
    );
    assert!(policy.capabilities().contains(SandboxCapabilities::EXECUTE));
}

#[test]
fn policy_round_trips_through_launch_env_with_the_same_paths() {
    // The launcher writes this policy into the child environment and the helper
    // decodes it unchanged: grants cannot drift between the two sides.
    let policy = SandboxPolicy::for_role(SandboxRole::Renderer)
        .read_write("/tmp/megi-slot")
        .read_only("/tmp/megi-doc/index.html")
        .allow_network(true);
    let env = policy.launch_env();
    let helper = SandboxPolicy::from_launch_env(&env).expect("helper decodes launcher policy");

    assert_eq!(helper, policy);
    assert_eq!(helper.read_paths(), policy.read_paths());
    assert_eq!(helper.write_paths(), policy.write_paths());
    assert_eq!(helper.allows_network(), policy.allows_network());
    assert_eq!(helper.capabilities(), policy.capabilities());
}

#[cfg(unix)]
#[test]
fn launch_env_preserves_non_utf8_paths() {
    use std::os::unix::ffi::OsStringExt;

    let raw = PathBuf::from(OsString::from_vec(b"/tmp/megi-\xff-doc.html".to_vec()));
    let policy = SandboxPolicy::for_role(SandboxRole::Renderer).read_only(raw.clone());
    let helper = SandboxPolicy::from_launch_env(&policy.launch_env()).expect("decode");

    assert_eq!(helper.read_paths(), &[raw]);
}

#[test]
fn missing_or_unrecognized_network_value_denies_network() {
    let mut env = SandboxPolicy::for_role(SandboxRole::NetworkService).launch_env();
    env.retain(|(key, _)| key.to_str() != Some("MEGI_SANDBOX_ALLOW_NETWORK"));
    assert!(
        !SandboxPolicy::from_launch_env(&env)
            .expect("decode without network")
            .allows_network()
    );

    env.push((
        OsString::from("MEGI_SANDBOX_ALLOW_NETWORK"),
        OsString::from("true"),
    ));
    assert!(
        !SandboxPolicy::from_launch_env(&env)
            .expect("decode with unknown network token")
            .allows_network()
    );
}

#[test]
fn truncated_policy_env_is_rejected_instead_of_silently_narrowed() {
    let policy = SandboxPolicy::for_role(SandboxRole::Renderer)
        .read_only("/docs/a.html")
        .read_only("/docs/b.html");
    let mut env = policy.launch_env();
    env.retain(|(key, _)| key.to_str() != Some("MEGI_SANDBOX_READ_1"));

    assert!(SandboxPolicy::from_launch_env(&env).is_err());
}

#[test]
fn prepare_launch_carries_the_policy_and_the_host_platform_descriptor() {
    let policy = SandboxPolicy::for_role(SandboxRole::Renderer)
        .read_write("/tmp/megi-slot")
        .read_only("/tmp/megi-doc/index.html")
        .allow_network(false);
    let prepared = megi_sandbox::prepare_launch(&policy).expect("prepare launch");

    let helper = SandboxPolicy::from_launch_env(prepared.env()).expect("helper decodes policy");
    assert_eq!(helper, policy);

    #[cfg(target_os = "linux")]
    assert_eq!(prepared.platform(), &PlatformLaunch::HelperApplied);
    #[cfg(not(any(target_os = "linux", target_os = "macos", target_os = "windows")))]
    assert_eq!(prepared.platform(), &PlatformLaunch::Unsupported);
}

#[test]
fn macos_seatbelt_sbpl_grants_scratch_write_explicit_reads_and_blocks_network_by_default() {
    let policy = SandboxPolicy::for_role(SandboxRole::Renderer)
        .read_write("/tmp/megi-slot-1")
        .read_only("/tmp/megi-doc/index.html")
        .allow_network(false);
    let denied_net = build_macos_sbpl_profile(&policy).expect("valid sbpl");
    assert!(denied_net.contains("(version 1)"));
    assert!(denied_net.contains("(deny default)"));
    assert!(denied_net.contains("(allow file-write* (subpath \"/tmp/megi-slot-1\"))"));
    assert!(denied_net.contains("(allow file-read* (literal \"/tmp/megi-doc/index.html\"))"));
    assert!(denied_net.contains("(deny network*)"));
    assert!(!denied_net.contains("(allow network-outbound)"));

    let allowed_net =
        build_macos_sbpl_profile(&policy.clone().allow_network(true)).expect("net sbpl");
    assert!(allowed_net.contains("(allow network-outbound)"));

    // Path injection (quote or newline or NUL) must be rejected cleanly.
    let bad_path = SandboxPolicy::for_role(SandboxRole::Renderer)
        .read_write("/tmp/evil\") (allow file-write*");
    assert!(build_macos_sbpl_profile(&bad_path).is_err());
    let newline_path = SandboxPolicy::for_role(SandboxRole::Renderer)
        .read_write("/tmp/megi-slot-1")
        .read_only("/tmp/evil\n(allow default)");
    assert!(build_macos_sbpl_profile(&newline_path).is_err());
}

#[test]
fn windows_policy_enforces_low_integrity_job_limits_and_path_sanitization() {
    let policy = SandboxPolicy::for_role(SandboxRole::Renderer)
        .read_write("C:\\Users\\megi\\AppData\\Local\\Temp\\slot-1")
        .read_only("C:\\Users\\megi\\Documents\\page.html")
        .allow_network(false);
    let isolated = build_windows_policy(&policy).expect("valid win policy");
    assert_eq!(isolated.integrity_level(), "S-1-16-4096");
    assert_eq!(isolated.active_process_limit(), 1);
    assert!(isolated.kill_on_job_close());
    assert!(!isolated.allow_network());
    assert_eq!(isolated.read_paths().len(), 1);
    assert_eq!(isolated.write_paths().len(), 1);

    let networked =
        build_windows_policy(&policy.clone().allow_network(true)).expect("win net policy");
    assert!(networked.allow_network());

    // Parent-dir traversal and NUL bytes must fail cleanly.
    let bad_traversal =
        SandboxPolicy::for_role(SandboxRole::Renderer).read_only("C:\\Users\\..\\escape.html");
    assert!(build_windows_policy(&bad_traversal).is_err());
    let bad_nul = SandboxPolicy::for_role(SandboxRole::Renderer).read_write("/tmp/bad\0path");
    assert!(build_windows_policy(&bad_nul).is_err());
}
