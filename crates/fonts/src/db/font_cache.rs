//! Persistent index for the host font scan.
//!
//! `fontdb::Database::load_system_fonts()` reads and parses every installed face. On a
//! cold page cache that is hundreds of MiB of I/O and seconds of work before the page is
//! laid out, even though a render normally touches a handful of families. The index keeps
//! the parsed `FaceInfo` metadata on disk and revalidates it with a metadata fingerprint
//! (path, length, mtime); a cache hit registers the faces without opening a font file.
//!
//! The cache is deliberately best-effort: a missing directory, an unreadable file, a
//! corrupt/old format or a changed font tree all fall back to the normal scan. It never
//! changes which faces exist, only whether their metadata had to be parsed again. The
//! format is versioned (`MEGIFONT1`) and bounded while reading.

use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use fontdb::{FaceInfo, ID, Language, Source, Stretch, Style, Weight};

const MAGIC: &[u8; 8] = b"MEGIFNT1";
const MAX_CACHE_BYTES: u64 = 64 * 1024 * 1024;
const MAX_FACES: u32 = 200_000;
const MAX_STRING_BYTES: u32 = 1 << 20;
const MAX_ROOTS: u32 = 4096;

/// Cache file used by the process. `MEGI_FONT_CACHE` is an explicit override (tests,
/// sandboxes); otherwise use the XDG cache home and finally `$HOME/.cache`.
pub(super) fn default_path() -> Option<PathBuf> {
    if let Some(path) = std::env::var_os("MEGI_FONT_CACHE") {
        return Some(PathBuf::from(path));
    }
    let base = std::env::var_os("XDG_CACHE_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".cache")))?;
    Some(base.join("megi").join("system-fonts.idx"))
}

/// Reads a cache file and returns its faces after revalidating the font tree.
pub(super) fn load(path: &Path) -> Option<Vec<FaceInfo>> {
    let bytes = std::fs::read(path).ok()?;
    if bytes.len() as u64 > MAX_CACHE_BYTES {
        return None;
    }
    let mut reader = Reader {
        bytes: &bytes,
        at: 0,
    };
    if reader.take(MAGIC.len())? != MAGIC {
        return None;
    }
    let stored = reader.u64()?;
    let root_count = reader.u32()?;
    if root_count > MAX_ROOTS {
        return None;
    }
    let mut roots = Vec::with_capacity(root_count as usize);
    for _ in 0..root_count {
        roots.push(PathBuf::from(reader.string()?));
    }
    if fingerprint(&roots) != stored {
        return None;
    }
    let face_count = reader.u32()?;
    if face_count > MAX_FACES {
        return None;
    }
    let mut faces = Vec::with_capacity(face_count as usize);
    for _ in 0..face_count {
        let source = PathBuf::from(reader.string()?);
        let index = reader.u32()?;
        let post_script_name = reader.string()?;
        let family_count = reader.u32()?;
        if family_count > 4096 {
            return None;
        }
        let mut families = Vec::with_capacity(family_count as usize);
        for _ in 0..family_count {
            families.push((reader.string()?, Language::Unknown));
        }
        let style = match reader.u8()? {
            0 => Style::Normal,
            1 => Style::Italic,
            2 => Style::Oblique,
            _ => return None,
        };
        let weight = Weight(reader.u16()?);
        let stretch = stretch_from_u8(reader.u8()?)?;
        let monospaced = reader.u8()? != 0;
        faces.push(FaceInfo {
            id: ID::dummy(),
            source: Source::File(source),
            index,
            families,
            post_script_name,
            style,
            weight,
            stretch,
            monospaced,
        });
    }
    if reader.at != bytes.len() || faces.is_empty() {
        return None;
    }
    Some(faces)
}

/// Serializes `faces` and the roots that fingerprint them. Errors are ignored by the
/// caller: a read-only cache directory must not break rendering.
pub(super) fn store(path: &Path, roots: &[PathBuf], faces: &[FaceInfo]) {
    let roots: Vec<PathBuf> = dedup_roots(roots);
    let stamp = fingerprint(&roots);
    let mut bytes = Vec::with_capacity(64 + faces.len() * 128);
    bytes.extend_from_slice(MAGIC);
    put_u64(&mut bytes, stamp);
    put_u32(&mut bytes, roots.len() as u32);
    for root in &roots {
        put_string(&mut bytes, &root.to_string_lossy());
    }
    let faces: Vec<&FaceInfo> = faces
        .iter()
        .filter(|face| matches!(&face.source, Source::File(_) | Source::SharedFile(..)))
        .collect();
    put_u32(&mut bytes, faces.len() as u32);
    for face in faces {
        let (path, _) = match &face.source {
            Source::File(path) => (path, ()),
            Source::SharedFile(path, _) => (path, ()),
            Source::Binary(_) => continue,
        };
        put_string(&mut bytes, &path.to_string_lossy());
        put_u32(&mut bytes, face.index);
        put_string(&mut bytes, &face.post_script_name);
        put_u32(&mut bytes, face.families.len() as u32);
        for (family, _) in &face.families {
            put_string(&mut bytes, family);
        }
        bytes.push(match face.style {
            Style::Normal => 0,
            Style::Italic => 1,
            Style::Oblique => 2,
        });
        put_u16(&mut bytes, face.weight.0);
        bytes.push(face.stretch.to_number() as u8);
        bytes.push(u8::from(face.monospaced));
    }
    if let Some(parent) = path.parent()
        && std::fs::create_dir_all(parent).is_err()
    {
        return;
    }
    let tmp = path.with_extension(format!("tmp-{}", std::process::id()));
    if std::fs::write(&tmp, &bytes).is_ok() {
        let _ = std::fs::rename(&tmp, path);
    } else {
        let _ = std::fs::remove_file(&tmp);
    }
}

/// Roots that identify the host scan: standard font directories, the parents of the
/// loaded faces (covers extra fontconfig dirs) and the config files that can add dirs.
pub(super) fn cache_roots(faces: impl Iterator<Item = FaceInfo>) -> Vec<PathBuf> {
    let mut roots = standard_roots();
    for face in faces {
        let path = match &face.source {
            Source::File(path) | Source::SharedFile(path, _) => path,
            Source::Binary(_) => continue,
        };
        if let Some(parent) = path.parent() {
            roots.push(parent.to_path_buf());
        }
    }
    dedup_roots(&roots)
}

fn standard_roots() -> Vec<PathBuf> {
    let mut roots = vec![
        PathBuf::from("/usr/share/fonts"),
        PathBuf::from("/usr/local/share/fonts"),
        PathBuf::from("/etc/fonts/fonts.conf"),
        PathBuf::from("/etc/fonts/local.conf"),
        PathBuf::from("/etc/fonts/conf.d"),
    ];
    if let Some(home) = std::env::var_os("HOME") {
        let home = PathBuf::from(home);
        roots.push(home.join(".fonts"));
        roots.push(home.join(".local/share/fonts"));
        roots.push(home.join(".config/fontconfig/fonts.conf"));
        roots.push(home.join(".config/fontconfig/conf.d"));
    }
    if let Some(data) = std::env::var_os("XDG_DATA_HOME") {
        roots.push(PathBuf::from(data).join("fonts"));
    }
    if let Some(config) = std::env::var_os("XDG_CONFIG_HOME") {
        let config = PathBuf::from(config);
        roots.push(config.join("fontconfig/fonts.conf"));
        roots.push(config.join("fontconfig/conf.d"));
    }
    roots
}

fn dedup_roots(roots: &[PathBuf]) -> Vec<PathBuf> {
    let mut roots: Vec<PathBuf> = roots.to_vec();
    roots.sort();
    roots.dedup();
    // A standard root already covers every face directory below it; walking both would
    // stat and hash the same files twice on every cache validation.
    let mut kept: Vec<PathBuf> = Vec::with_capacity(roots.len());
    for root in roots {
        if kept.iter().any(|parent| root.starts_with(parent)) {
            continue;
        }
        kept.push(root);
    }
    kept
}

/// Metadata fingerprint of every font file under `roots`, plus each root's own state.
///
/// A cache hit must not parse fonts, but it can afford `stat` calls: missing/added files,
/// a reinstall with a new length/mtime, or a newly created root all change the hash.
fn fingerprint(roots: &[PathBuf]) -> u64 {
    let mut entries: Vec<(PathBuf, u64, u64, u32)> = Vec::new();
    for root in roots {
        walk(root, 0, &mut entries);
    }
    entries.sort_by(|left, right| left.0.cmp(&right.0));
    let mut hasher = DefaultHasher::new();
    for (path, len, modified, mode) in entries {
        path.hash(&mut hasher);
        len.hash(&mut hasher);
        modified.hash(&mut hasher);
        mode.hash(&mut hasher);
    }
    hasher.finish()
}

fn walk(path: &Path, depth: usize, out: &mut Vec<(PathBuf, u64, u64, u32)>) {
    if depth > 32 {
        return;
    }
    let Ok(meta) = std::fs::symlink_metadata(path) else {
        return;
    };
    if meta.file_type().is_symlink() {
        return;
    }
    if meta.is_file() {
        if is_font_file(path) || is_config_file(path) {
            let modified = meta
                .modified()
                .ok()
                .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
                .map_or(0, |age| age.as_secs() ^ u64::from(age.subsec_nanos()));
            out.push((path.to_path_buf(), meta.len(), modified, 0));
        }
        return;
    }
    if meta.is_dir() {
        out.push((path.to_path_buf(), 0, 0, 1));
        let Ok(entries) = std::fs::read_dir(path) else {
            return;
        };
        for entry in entries.flatten() {
            walk(&entry.path(), depth + 1, out);
        }
    }
}

fn is_font_file(path: &Path) -> bool {
    path.extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| {
            matches!(
                extension.to_ascii_lowercase().as_str(),
                "ttf" | "ttc" | "otf" | "otc"
            )
        })
}

fn is_config_file(path: &Path) -> bool {
    path.file_name()
        .and_then(|name| name.to_str())
        .is_some_and(|name| name == "fonts.conf" || name == "local.conf")
}

fn stretch_from_u8(value: u8) -> Option<Stretch> {
    Some(match value {
        1 => Stretch::UltraCondensed,
        2 => Stretch::ExtraCondensed,
        3 => Stretch::Condensed,
        4 => Stretch::SemiCondensed,
        5 => Stretch::Normal,
        6 => Stretch::SemiExpanded,
        7 => Stretch::Expanded,
        8 => Stretch::ExtraExpanded,
        9 => Stretch::UltraExpanded,
        _ => return None,
    })
}

struct Reader<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl<'a> Reader<'a> {
    fn take(&mut self, len: usize) -> Option<&'a [u8]> {
        let end = self.at.checked_add(len)?;
        let slice = self.bytes.get(self.at..end)?;
        self.at = end;
        Some(slice)
    }

    fn u8(&mut self) -> Option<u8> {
        self.take(1).map(|bytes| bytes[0])
    }

    fn u16(&mut self) -> Option<u16> {
        self.take(2)
            .map(|bytes| u16::from_le_bytes([bytes[0], bytes[1]]))
    }

    fn u32(&mut self) -> Option<u32> {
        self.take(4)
            .map(|bytes| u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
    }

    fn u64(&mut self) -> Option<u64> {
        self.take(8).map(|bytes| {
            u64::from_le_bytes([
                bytes[0], bytes[1], bytes[2], bytes[3], bytes[4], bytes[5], bytes[6], bytes[7],
            ])
        })
    }

    fn string(&mut self) -> Option<String> {
        let len = self.u32()?;
        if len > MAX_STRING_BYTES {
            return None;
        }
        String::from_utf8(self.take(len as usize)?.to_vec()).ok()
    }
}

fn put_u16(out: &mut Vec<u8>, value: u16) {
    out.extend_from_slice(&value.to_le_bytes());
}

fn put_u32(out: &mut Vec<u8>, value: u32) {
    out.extend_from_slice(&value.to_le_bytes());
}

fn put_u64(out: &mut Vec<u8>, value: u64) {
    out.extend_from_slice(&value.to_le_bytes());
}

fn put_string(out: &mut Vec<u8>, value: &str) {
    let bytes = value.as_bytes();
    put_u32(out, bytes.len() as u32);
    out.extend_from_slice(bytes);
}

#[cfg(test)]
mod tests {
    use super::*;
    use fontdb::Database;

    fn temp_dir(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("megi-font-cache-{}-{name}", std::process::id()));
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
}
