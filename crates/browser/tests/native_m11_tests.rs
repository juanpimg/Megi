//! M11#1 integration tests: native permission broker, `<input type=file>` picker,
//! privileged credential store (opaque tokens only to renderer), and OS capability matrix.

use std::path::PathBuf;

use megi_browser::native::{
    Capability, CapabilityStatus, CredentialStore, FileInputSpec, FileSelectionOutcome,
    NotificationBackendKind, NotificationOutcome, NotificationRequest, OsNotifications,
    PermissionBroker, PermissionDecision, PermissionState, apply_file_selection_to_dom,
    current_os_matrix, parse_accept_filters, select_files_for_input,
};
use megi_browser::platform::{DialogBackendKind, OsDialogs};
use megi_webview::html::parse_document;

fn unique_tmp_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "megi-native-m11-{tag}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0)
    ));
    std::fs::create_dir_all(&dir).expect("create temp test dir");
    dir
}

#[cfg(unix)]
fn write_fake_dialog_script(dir: &std::path::Path, name: &str, body: &str) -> PathBuf {
    use std::os::unix::fs::PermissionsExt;
    let path = dir.join(name);
    std::fs::write(&path, body).expect("write helper script");
    let mut perms = std::fs::metadata(&path).unwrap().permissions();
    perms.set_mode(0o755);
    std::fs::set_permissions(&path, perms).expect("chmod helper script");
    path
}

#[test]
fn permission_broker_requires_explicit_consent_and_blocks_opaque_origins() {
    let mut broker = PermissionBroker::new();
    assert_eq!(
        broker.state("https://example.org", Capability::FilePicker),
        PermissionState::Prompt
    );

    let denied = broker.request("https://example.org", Capability::Credentials, || {
        PermissionDecision::Deny
    });
    assert_eq!(denied, PermissionState::Denied);
    assert_eq!(
        broker.state("https://example.org", Capability::Credentials),
        PermissionState::Denied
    );
    assert_eq!(broker.audit_log().len(), 1);

    let mut prompted = false;
    let opaque = broker.request("data:text/html,hi", Capability::Credentials, || {
        prompted = true;
        PermissionDecision::Allow
    });
    assert_eq!(opaque, PermissionState::Denied);
    assert!(!prompted, "opaque origins must be denied before prompting");
}

#[test]
fn accept_attribute_parses_extensions_and_mime_wildcards() {
    let filters = parse_accept_filters("image/*, .pdf, text/plain");
    assert!(!filters.is_empty());
    let all_exts: Vec<&str> = filters
        .iter()
        .flat_map(|f| f.extensions.iter().map(String::as_str))
        .collect();
    assert!(all_exts.contains(&"png"));
    assert!(all_exts.contains(&"pdf"));
    assert!(all_exts.contains(&"txt"));
}

#[cfg(unix)]
#[test]
fn file_picker_selects_multiple_cancels_and_uses_fakepath_in_dom() {
    let dir = unique_tmp_dir("files");
    let f1 = dir.join("report.pdf");
    let f2 = dir.join("notes.txt");
    std::fs::write(&f1, b"%PDF-1.4 sample").unwrap();
    std::fs::write(&f2, b"hello megi").unwrap();

    let script = write_fake_dialog_script(
        &dir,
        "fake-zenity-multi.sh",
        &format!(
            "#!/bin/sh\nprintf '%s\\n%s\\n' '{}' '{}'\n",
            f1.display(),
            f2.display()
        ),
    );
    let dialogs = OsDialogs::with_backend_binary(DialogBackendKind::Zenity, script);
    let mut broker = PermissionBroker::new();

    let spec = FileInputSpec {
        title: "Seleccionar archivos".to_owned(),
        accept: vec![".pdf".to_owned(), ".txt".to_owned()],
        multiple: true,
        default_dir: Some(dir.clone()),
    };

    let outcome =
        select_files_for_input(&mut broker, "https://app.example", &spec, &dialogs, || {
            PermissionDecision::Allow
        });
    let selected = match outcome {
        FileSelectionOutcome::Selected(files) => files,
        other => panic!("expected Selected, got {other:?}"),
    };
    assert_eq!(selected.len(), 2);
    assert_eq!(selected[0].file_name, "report.pdf");
    assert_eq!(selected[0].mime_type, "application/pdf");
    assert_eq!(selected[1].file_name, "notes.txt");
    assert_eq!(selected[1].size_bytes, 10);

    let mut doc = parse_document("<input id='up' type='file' multiple>", false);
    let input_id = doc.get_element_by_id("up").expect("#up exists");
    apply_file_selection_to_dom(&mut doc, input_id, &selected);
    let el = doc.node(input_id).as_element().unwrap();
    let dom_val = el.get_attribute("value").unwrap_or("");
    assert_eq!(dom_val, r"C:\fakepath\report.pdf");
    assert!(
        !dom_val.contains(&dir.to_string_lossy().to_string()),
        "DOM value must never leak host filesystem directory"
    );
    assert_eq!(el.get_attribute("data-megi-file-count"), Some("2"));

    let cancel_script =
        write_fake_dialog_script(&dir, "fake-zenity-cancel.sh", "#!/bin/sh\nexit 1\n");
    let cancel_dialogs = OsDialogs::with_backend_binary(DialogBackendKind::Zenity, cancel_script);
    let cancelled = select_files_for_input(
        &mut broker,
        "https://app.example",
        &spec,
        &cancel_dialogs,
        || PermissionDecision::Allow,
    );
    assert_eq!(cancelled, FileSelectionOutcome::Cancelled);

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn credentials_stay_in_privileged_store_and_renderer_receives_opaque_tokens_only() {
    let mut broker = PermissionBroker::new();
    let mut store = CredentialStore::in_memory();

    let secret = "s3cr3t-P@ssw0rd-99!";
    let token = store
        .save(
            &mut broker,
            "https://bank.example",
            "alice@example.org",
            secret,
            || PermissionDecision::Allow,
        )
        .expect("save credential with explicit consent");

    let debug_str = format!("{token:?}");
    assert!(!debug_str.contains(secret));
    assert!(!token.as_str().contains(secret));

    let entries = store.list_for_origin("https://bank.example");
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].username, "alice@example.org");
    assert_eq!(entries[0].token, token);

    assert!(store.list_for_origin("https://evil.example").is_empty());
    assert_eq!(
        store.resolve_secret_privileged("https://evil.example", &token),
        None
    );

    assert_eq!(
        store
            .resolve_secret_privileged("https://bank.example", &token)
            .as_deref(),
        Some(secret)
    );

    assert!(
        store
            .delete("https://bank.example", "alice@example.org")
            .unwrap()
    );
    assert!(store.list_for_origin("https://bank.example").is_empty());
}

#[test]
fn native_capability_matrix_declares_all_six_capabilities() {
    let matrix = current_os_matrix();
    assert_eq!(matrix.entries().len(), 6);
    for cap in Capability::ALL {
        let entry = matrix
            .entries()
            .iter()
            .find(|e| e.capability == cap)
            .unwrap_or_else(|| panic!("missing capability {cap:?} in matrix"));
        assert!(matches!(
            entry.status,
            CapabilityStatus::Enforced
                | CapabilityStatus::BestEffort
                | CapabilityStatus::Unsupported
        ));
    }
}

#[cfg(unix)]
#[test]
fn notifications_require_granted_permission_and_dispatch_via_os_backend() {
    let dir = unique_tmp_dir("notify");
    let log_file = dir.join("notify.log");
    let script = write_fake_dialog_script(
        &dir,
        "fake-notify-send.sh",
        &format!(
            "#!/bin/sh\nprintf '%s\\n' \"$*\" >> '{}'\n",
            log_file.display()
        ),
    );
    let notifier =
        OsNotifications::with_backend_binary(NotificationBackendKind::NotifySend, script);
    let mut broker = PermissionBroker::new();
    let req = NotificationRequest {
        title: "Alerta".to_owned(),
        body: "Descarga completa".to_owned(),
        tag: None,
    };

    // Denied permission must NEVER invoke OS binary.
    let denied = notifier.dispatch(&mut broker, "https://blocked.example", &req, || {
        PermissionDecision::Deny
    });
    assert_eq!(denied, NotificationOutcome::Denied);
    assert!(!log_file.exists());

    // Opaque origin must ALWAYS be denied.
    let opaque = notifier.dispatch(&mut broker, "data:text/html,x", &req, || {
        PermissionDecision::Allow
    });
    assert_eq!(opaque, NotificationOutcome::Denied);
    assert!(!log_file.exists());

    // Explicit consent dispatches via OS notify-send helper.
    let sent = notifier.dispatch(&mut broker, "https://ok.example", &req, || {
        PermissionDecision::Allow
    });
    assert_eq!(sent, NotificationOutcome::Sent);
    let recorded = std::fs::read_to_string(&log_file).expect("notify log written");
    assert!(recorded.contains("Alerta"), "{recorded}");
    assert!(recorded.contains("Descarga completa"), "{recorded}");

    let _ = std::fs::remove_dir_all(&dir);
}
