//! M10#4 TDD tests for MV3 extension manifest parsing, permission isolation, and storage boundaries.

use super::{ExtensionError, ExtensionHost, ExtensionManifest, ExtensionPermission};

const DOCS_EXT_MANIFEST: &str = r#"{
  "manifest_version": 3,
  "name": "Docs Reader",
  "version": "1.2.0",
  "permissions": ["storage", "scripting"],
  "host_permissions": ["https://docs.example/*"],
  "content_scripts": [
    { "matches": ["https://docs.example/*"], "js": ["reader.js"] }
  ]
}"#;

#[test]
fn parses_valid_mv3_manifest_and_rejects_v2_or_javascript_origins() {
    let parsed =
        ExtensionManifest::parse_json("ext-docs", DOCS_EXT_MANIFEST).expect("valid mv3 manifest");
    assert_eq!(parsed.id(), "ext-docs");
    assert_eq!(parsed.name(), "Docs Reader");
    assert!(parsed.has_permission(ExtensionPermission::Storage));
    assert!(parsed.has_permission(ExtensionPermission::Scripting));
    assert!(!parsed.has_permission(ExtensionPermission::Cookies));
    assert!(parsed.allows_host("https://docs.example/guide"));
    assert!(!parsed.allows_host("https://bank.example/login"));

    let v2 = r#"{ "manifest_version": 2, "name": "Old", "version": "1.0" }"#;
    assert!(matches!(
        ExtensionManifest::parse_json("ext-old", v2),
        Err(ExtensionError::InvalidManifest(_))
    ));

    let bad_scheme = r#"{
      "manifest_version": 3,
      "name": "Bad",
      "version": "1.0",
      "host_permissions": ["javascript:alert(1)"]
    }"#;
    assert!(matches!(
        ExtensionManifest::parse_json("ext-bad", bad_scheme),
        Err(ExtensionError::InvalidManifest(_))
    ));
}

#[test]
fn host_enforces_origin_isolation_consent_audit_and_storage_namespaces() {
    let mut host = ExtensionHost::new();
    host.install("ext-docs", DOCS_EXT_MANIFEST)
        .expect("install ext-docs");
    host.install(
        "ext-other",
        r#"{
          "manifest_version": 3,
          "name": "Other",
          "version": "0.1.0",
          "permissions": ["storage"]
        }"#,
    )
    .expect("install ext-other");

    // Denied until host grants consent even on matching host_permissions, and always denied on non-matching host.
    let no_consent = host.scripts_for_navigation("ext-docs", "https://docs.example/intro");
    assert!(matches!(
        no_consent,
        Err(ExtensionError::PermissionDenied { .. })
    ));

    host.grant_origin_consent("ext-docs", "https://docs.example");
    let bank_denied = host.scripts_for_navigation("ext-docs", "https://bank.example/account");
    assert!(matches!(
        bank_denied,
        Err(ExtensionError::PermissionDenied { .. })
    ));
    assert!(
        host.audit_log()
            .iter()
            .any(|e| e.contains("ext-docs") && e.contains("bank.example")),
        "unauthorized attempt must leave audit trail"
    );

    let allowed = host
        .scripts_for_navigation("ext-docs", "https://docs.example/intro")
        .expect("authorized content script");
    assert_eq!(allowed, vec!["reader.js".to_owned()]);

    // Per-extension isolated storage namespaces: writes never leak across extension IDs.
    host.set_storage("ext-docs", "theme", "solarized")
        .expect("ext-docs write");
    assert_eq!(
        host.get_storage("ext-docs", "theme").unwrap().as_deref(),
        Some("solarized")
    );
    assert_eq!(host.get_storage("ext-other", "theme").unwrap(), None);

    // Extension without `storage` permission cannot access storage at all.
    host.install(
        "ext-no-store",
        r#"{ "manifest_version": 3, "name": "NoStore", "version": "1.0", "permissions": [] }"#,
    )
    .unwrap();
    assert!(matches!(
        host.set_storage("ext-no-store", "k", "v"),
        Err(ExtensionError::PermissionDenied { .. })
    ));
}
