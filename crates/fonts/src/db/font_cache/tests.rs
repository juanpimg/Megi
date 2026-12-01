//! Round-trip tests for the persistent font index.

use super::*;
use fontdb::Database;

fn temp_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("megi-font-cache-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("temp dir");
    dir
}

#[test]
fn round_trip_preserves_faces_and_rejects_a_changed_tree() {
    let dir = temp_dir("roundtrip");
    let font = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("assets/DejaVuSans.ttf");
    let font = std::fs::copy(font, dir.join("face.ttf")).expect("copy font");
    let mut db = Database::new();
    db.load_fonts_dir(&dir);
    let faces: Vec<FaceInfo> = db.faces().cloned().collect();
    assert!(!faces.is_empty());
    let roots = vec![dir.clone()];
    let cache = dir.join("cache.idx");
    store(&cache, &roots, &faces);

    let loaded = load(&cache).expect("cache hit");
    assert_eq!(loaded.len(), faces.len());
    for (before, after) in faces.iter().zip(&loaded) {
        assert_eq!(before.post_script_name, after.post_script_name);
        let before_names: Vec<&str> = before
            .families
            .iter()
            .map(|(name, _)| name.as_str())
            .collect();
        let after_names: Vec<&str> = after
            .families
            .iter()
            .map(|(name, _)| name.as_str())
            .collect();
        assert_eq!(before_names, after_names);
        assert_eq!(before.weight, after.weight);
        assert_eq!(before.style, after.style);
        assert_eq!(before.stretch, after.stretch);
        assert_eq!(before.index, after.index);
        assert!(matches!(after.source, Source::File(_)));
    }
    assert_eq!(loaded[0].id, ID::dummy());

    // A new file changes the directory fingerprint: the next process must rescan.
    std::fs::copy(dir.join("face.ttf"), dir.join("new.ttf")).expect("copy second font");
    assert!(load(&cache).is_none(), "the cache must follow the tree");
    let _ = font;
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn corrupt_or_truncated_cache_is_rejected() {
    let dir = temp_dir("corrupt");
    let cache = dir.join("cache.idx");
    std::fs::write(&cache, b"not a megifont cache").expect("write");
    assert!(load(&cache).is_none());
    std::fs::write(&cache, MAGIC).expect("write magic");
    assert!(load(&cache).is_none());
    let _ = std::fs::remove_dir_all(&dir);
}
