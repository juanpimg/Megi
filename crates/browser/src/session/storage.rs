use super::*;

#[cfg(unix)]
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt};

fn create_private_dirs(path: &Path) -> io::Result<()> {
    #[cfg(unix)]
    {
        let mut builder = fs::DirBuilder::new();
        builder.recursive(true).mode(0o700);
        builder.create(path)?;

        fs::set_permissions(path, fs::Permissions::from_mode(0o700))
    }
    #[cfg(not(unix))]
    {
        fs::create_dir_all(path)
    }
}

fn restrict_temporary(file: &fs::File) -> io::Result<()> {
    #[cfg(unix)]
    {
        file.set_permissions(fs::Permissions::from_mode(0o600))
    }
    #[cfg(not(unix))]
    {
        let _ = file;
        Ok(())
    }
}

/// Maximum size of a session file accepted from disk (bytes).
///
/// `fs::read_to_string` on an unbounded path (`/dev/zero`, a huge file or a FIFO) would
/// read until OOM; the cap also bounds the parsed JSON tree before `normalize` truncates.
pub const MAX_SESSION_BYTES: u64 = 4 * 1024 * 1024;

#[derive(Clone, Debug, PartialEq)]
pub struct LoadedSession {
    pub session: Option<Session>,

    pub warning: Option<String>,
}

pub fn load(path: &Path) -> LoadedSession {
    let mut bytes = Vec::new();
    let read = fs::File::open(path).and_then(|file| {
        let mut reader = file.take(MAX_SESSION_BYTES + 1);
        reader.read_to_end(&mut bytes)
    });
    match read {
        Ok(_) if bytes.len() as u64 > MAX_SESSION_BYTES => LoadedSession {
            session: None,
            warning: Some(format!(
                "ignoring session file {} larger than {} bytes",
                path.display(),
                MAX_SESSION_BYTES
            )),
        },
        Ok(_) => match String::from_utf8(bytes)
            .map_err(|error| error.utf8_error().to_string())
            .and_then(|text| Session::from_json(&text))
        {
            Ok(session) => LoadedSession {
                session: Some(session),
                warning: None,
            },
            Err(error) => LoadedSession {
                session: None,
                warning: Some(format!(
                    "ignoring corrupt session file {}: {error}",
                    path.display()
                )),
            },
        },
        Err(error) if error.kind() == io::ErrorKind::NotFound => LoadedSession {
            session: None,
            warning: None,
        },
        Err(error) => LoadedSession {
            session: None,
            warning: Some(format!(
                "cannot read session file {}: {error}",
                path.display()
            )),
        },
    }
}

pub fn save(path: &Path, session: &Session) -> io::Result<()> {
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        create_private_dirs(parent)?;
    }
    let json = session.to_json();
    if json.len() as u64 > MAX_SESSION_BYTES {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!(
                "session is {} bytes, larger than the {MAX_SESSION_BYTES}-byte read cap",
                json.len()
            ),
        ));
    }
    let temporary = write_temporary(path, json.as_bytes())?;
    let result = fs::rename(&temporary, path);
    if result.is_err() {
        let _ = fs::remove_file(&temporary);
    }
    result
}

pub(crate) struct TemporaryFileGuard {
    path: PathBuf,
    remove: bool,
}

impl TemporaryFileGuard {
    pub(crate) fn new(path: PathBuf) -> Self {
        Self { path, remove: true }
    }

    pub(crate) fn keep(mut self) {
        self.remove = false;
    }
}

impl Drop for TemporaryFileGuard {
    fn drop(&mut self) {
        if self.remove {
            let _ = fs::remove_file(&self.path);
        }
    }
}

pub(crate) fn write_temporary(path: &Path, contents: &[u8]) -> io::Result<PathBuf> {
    for _ in 0..16 {
        let candidate = unique_temporary_path(path);
        let mut options = fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        options.mode(0o600);
        match options.open(&candidate) {
            Ok(mut file) => {
                let guard = TemporaryFileGuard::new(candidate.clone());

                restrict_temporary(&file)?;
                if let Err(error) = file.write_all(contents) {
                    drop(file);
                    return Err(error);
                }
                guard.keep();
                return Ok(candidate);
            }
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(error),
        }
    }
    Err(io::Error::new(
        io::ErrorKind::AlreadyExists,
        "cannot create a unique session temporary",
    ))
}

pub(crate) fn unique_temporary_path(path: &Path) -> PathBuf {
    use std::sync::atomic::{AtomicU64, Ordering};
    static SEQUENCE: AtomicU64 = AtomicU64::new(0);
    let name = path
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| "session.json".to_string());
    let sequence = SEQUENCE.fetch_add(1, Ordering::Relaxed);
    path.with_file_name(format!(".{name}.{}.{sequence}.tmp", std::process::id()))
}

pub fn default_session_path(xdg_data_home: Option<&Path>, home: Option<&Path>) -> Option<PathBuf> {
    if let Some(xdg) = xdg_data_home
        && !xdg.as_os_str().is_empty()
    {
        return Some(xdg.join("megi").join(SESSION_FILE_NAME));
    }
    if let Some(home) = home
        && !home.as_os_str().is_empty()
    {
        let standard = home
            .join(".local")
            .join("share")
            .join("megi")
            .join(SESSION_FILE_NAME);
        return Some(standard);
    }
    None
}

pub fn resolve_session_path(explicit: Option<&Path>) -> Option<PathBuf> {
    if let Some(path) = explicit {
        return Some(path.to_path_buf());
    }
    let xdg = std::env::var_os("XDG_DATA_HOME").map(PathBuf::from);
    let home = std::env::var_os("HOME").map(PathBuf::from);
    default_session_path(xdg.as_deref(), home.as_deref())
}
