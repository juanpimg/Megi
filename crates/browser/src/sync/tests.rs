//! M10#4 TDD tests for end-to-end encrypted sync (`SyncProfile` + `EncryptedSyncEnvelope` + LWW merge).

use super::{EncryptedSyncEnvelope, SyncError, SyncProfile};

#[test]
fn e2e_sync_encrypts_bookmarks_prefs_and_extensions_without_plaintext_leak_and_detects_tampering() {
    let mut profile = SyncProfile::new("acct-jp");
    profile.upsert_bookmark("bm-1", "https://megi.browser/secret-bookmark", 10);
    profile.set_preference("ui.theme", "midnight", 12);
    profile.set_extension("ext-docs", "1.2.0", 15);

    let salt = [0x41u8; 16];
    let nonce = [0x7Bu8; 16];
    let mut envelope = profile
        .export_encrypted("correct-horse-battery-staple", salt, nonce)
        .expect("encrypt sync profile");

    let wire = envelope.to_json().expect("serialize envelope");
    assert!(
        !wire.contains("secret-bookmark") && !wire.contains("midnight"),
        "wire envelope must never expose plaintext sync fields"
    );

    let parsed_env = EncryptedSyncEnvelope::from_json(&wire).expect("parse envelope");
    let restored = SyncProfile::import_encrypted("correct-horse-battery-staple", &parsed_env)
        .expect("decrypt with valid passphrase");
    assert_eq!(restored, profile);

    assert_eq!(
        SyncProfile::import_encrypted("wrong-passphrase", &parsed_env),
        Err(SyncError::IntegrityFailed)
    );

    envelope.corrupt_ciphertext_byte_for_test(0);
    assert_eq!(
        SyncProfile::import_encrypted("correct-horse-battery-staple", &envelope),
        Err(SyncError::IntegrityFailed)
    );
}

#[test]
fn concurrent_profiles_merge_deterministically_by_lww_timestamps() {
    let mut device_a = SyncProfile::new("acct-jp");
    device_a.upsert_bookmark("bm-home", "https://old.example", 100);
    device_a.set_preference("zoom", "110", 200);
    device_a.set_extension("ext-docs", "1.2.0", 150);

    let mut device_b = SyncProfile::new("acct-jp");
    device_b.upsert_bookmark("bm-home", "https://new.example", 180);
    device_b.set_preference("zoom", "100", 120);
    device_b.set_extension("ext-docs", "1.3.0", 220);
    device_b.upsert_bookmark("bm-news", "https://news.example", 190);

    let mut ab = device_a.clone();
    ab.merge(&device_b);
    let mut ba = device_b.clone();
    ba.merge(&device_a);

    assert_eq!(ab, ba, "LWW merge must be commutative");
    assert_eq!(ab.bookmark("bm-home"), Some("https://new.example"));
    assert_eq!(ab.bookmark("bm-news"), Some("https://news.example"));
    assert_eq!(ab.preference("zoom"), Some("110"));
    assert_eq!(ab.extension_version("ext-docs"), Some("1.3.0"));
}
