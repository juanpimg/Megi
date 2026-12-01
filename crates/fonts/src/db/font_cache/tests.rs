//! Round-trip tests for the persistent font index.

use super::*;
use fontdb::{Database, Language};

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

/// Face metadata for a font file that does not exist on disk: the index only stores
/// metadata, so the round trip can be checked without a real font.
fn synthetic_face(path: PathBuf, families: &[(&str, Language)]) -> FaceInfo {
    FaceInfo {
        id: ID::dummy(),
        source: Source::File(path),
        index: 0,
        families: families
            .iter()
            .map(|(name, language)| ((*name).to_owned(), *language))
            .collect(),
        post_script_name: "Synthetic-Regular".to_owned(),
        style: Style::Normal,
        weight: Weight::NORMAL,
        stretch: Stretch::Normal,
        monospaced: false,
    }
}

fn family_names(face: &FaceInfo) -> Vec<String> {
    face.families.iter().map(|(name, _)| name.clone()).collect()
}

#[test]
fn round_trip_preserves_the_family_language_tag() {
    let dir = temp_dir("languages");
    // Three `name` records for name ID 1/16 on platform 3, encoding 1, carrying the
    // Windows language IDs (LCIDs) 0x0409 (English, US), 0x0411 (Japanese) and
    // 0x0804 (Chinese, PRC) plus one record whose language fontdb cannot map.
    // OpenType `name` table: <https://learn.microsoft.com/typography/opentype/spec/name>
    let faces = vec![synthetic_face(
        dir.join("synthetic.ttf"),
        &[
            ("Synthetic Sans", Language::English_UnitedStates),
            ("合成ゴシック", Language::Japanese_Japan),
            ("合成黑体", Language::Chinese_PeoplesRepublicOfChina),
            ("Synthetic Untagged", Language::Unknown),
        ],
    )];
    let roots = vec![dir.clone()];
    let cache = dir.join("cache.idx");
    store(&cache, &roots, &faces);

    let loaded = load(&cache).expect("cache hit");
    assert_eq!(loaded.len(), 1);
    assert_eq!(
        family_names(&loaded[0]),
        family_names(&faces[0]),
        "the family names themselves must survive the index"
    );
    assert_eq!(
        loaded[0].families, faces[0].families,
        "the language tag of every family name must survive the index"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn scanned_face_keeps_its_language_tag_after_a_cache_hit() {
    let dir = temp_dir("scanned-language");
    let font = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("assets/DejaVuSans.ttf");
    std::fs::copy(font, dir.join("face.ttf")).expect("copy font");
    let mut db = Database::new();
    db.load_fonts_dir(&dir);
    let faces: Vec<FaceInfo> = db.faces().cloned().collect();
    assert!(!faces.is_empty());
    // fontdb reports the English (US) record first; a cache hit must not lose it.
    assert_eq!(faces[0].families[0].1, Language::English_UnitedStates);

    let roots = vec![dir.clone()];
    let cache = dir.join("cache.idx");
    store(&cache, &roots, &faces);
    let loaded = load(&cache).expect("cache hit");
    assert_eq!(loaded[0].families, faces[0].families);
    let _ = std::fs::remove_dir_all(&dir);
}

/// Index bytes in the first on-disk format (`MEGIFNT1`): one face whose family names
/// are stored as bare strings, with no language tag.
fn legacy_index_bytes(roots: &[PathBuf], face: &FaceInfo) -> Vec<u8> {
    let mut bytes = Vec::new();
    bytes.extend_from_slice(b"MEGIFNT1");
    put_u64(&mut bytes, fingerprint(roots));
    put_u32(&mut bytes, roots.len() as u32);
    for root in roots {
        put_string(&mut bytes, &root.to_string_lossy());
    }
    put_u32(&mut bytes, 1);
    let Source::File(path) = &face.source else {
        panic!("the fixture must be file backed");
    };
    put_string(&mut bytes, &path.to_string_lossy());
    put_u32(&mut bytes, face.index);
    put_string(&mut bytes, &face.post_script_name);
    put_u32(&mut bytes, face.families.len() as u32);
    for name in family_names(face) {
        put_string(&mut bytes, &name);
    }
    bytes.push(0);
    put_u16(&mut bytes, face.weight.0);
    bytes.push(face.stretch.to_number() as u8);
    bytes.push(u8::from(face.monospaced));
    bytes
}

#[test]
fn legacy_version_index_is_discarded_and_regenerated() {
    let dir = temp_dir("legacy");
    let roots = vec![dir.clone()];
    let face = synthetic_face(
        dir.join("synthetic.ttf"),
        &[("Synthetic Sans", Language::English_UnitedStates)],
    );
    let cache = dir.join("cache.idx");
    std::fs::write(&cache, legacy_index_bytes(&roots, &face)).expect("write legacy index");
    assert!(
        load(&cache).is_none(),
        "an index written by the previous format must be discarded, not misread"
    );

    // The loader regenerates: the writer emits the current version, which loads back.
    store(&cache, &roots, std::slice::from_ref(&face));
    let loaded = load(&cache).expect("regenerated index");
    assert_eq!(loaded.len(), 1);
    assert_eq!(loaded[0].families, face.families);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn language_ids_use_the_opentype_windows_language_ids() {
    // Values from the OpenType `name` table, platform 3 (Windows), `languageID`.
    assert_eq!(language_ids::code(Language::Unknown), 0x0000);
    assert_eq!(language_ids::code(Language::English_UnitedStates), 0x0409);
    assert_eq!(language_ids::code(Language::Japanese_Japan), 0x0411);
    assert_eq!(
        language_ids::code(Language::Chinese_PeoplesRepublicOfChina),
        0x0804
    );
    assert_eq!(
        language_ids::code(Language::Spanish_ModernSort_Spain),
        0x0C0A
    );

    for language in [
        Language::Unknown,
        Language::English_UnitedStates,
        Language::English_UnitedKingdom,
        Language::Japanese_Japan,
        Language::Korean_Korea,
        Language::Chinese_Taiwan,
        Language::Russian_Russia,
        Language::Arabic_Egypt,
    ] {
        assert_eq!(
            language_ids::language(language_ids::code(language)),
            language,
            "{language:?} must survive the table round trip"
        );
    }
    // An ID fontdb 0.24 does not know degrades to `Unknown` instead of failing the read.
    assert_eq!(language_ids::language(0xFFFF), Language::Unknown);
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
