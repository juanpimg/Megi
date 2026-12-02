//! Fetching a resource the page points at so the shell can save it.
//!
//! The shell decides *when* something is a download (an `<a download>` link, a click on a
//! non-navigable type, a context-menu action); this module only turns a URL into bytes plus
//! the name to save them under, using the same fetch options (cookies, referrer policy,
//! networking switch) as the page itself.
//!
//! The suggested name comes from the final URL after redirects, because the resource does
//! not expose its headers: `Content-Disposition` filenames are not honoured yet. Names are
//! reduced to `[A-Za-z0-9._-]`, an empty result becomes `descarga`, and the size cap keeps a
//! hostile link from exhausting memory.
//!
//! Limits: no header-driven filename, no resume, no progress reporting, and only `http`,
//! `https` and `file` URLs are fetched.

use crate::net::{ResourceLoader, Url};
use crate::render::RenderOptions;

/// Largest payload a single download may carry (64 MiB).
pub const MAX_DOWNLOAD_BYTES: usize = 64 * 1024 * 1024;

/// A fetched resource ready to be written to disk.
#[derive(Debug)]
pub struct Download {
    /// Final URL after redirects.
    pub url: String,
    /// Sanitised file name suggested by the URL.
    pub name: String,
    /// Resolved content type (e.g. `application/pdf`).
    pub content_type: String,
    /// Raw bytes.
    pub bytes: Vec<u8>,
}

/// Fetches `url` with the page's fetch options.
///
/// # Errors
///
/// Returns a human-readable reason when the scheme is unsupported, the transfer fails, or
/// the payload exceeds [`MAX_DOWNLOAD_BYTES`].
pub fn fetch(url: &Url, options: &RenderOptions) -> Result<Download, String> {
    if !matches!(
        url.scheme(),
        crate::net::url::Scheme::Http
            | crate::net::url::Scheme::Https
            | crate::net::url::Scheme::File
    ) {
        return Err(format!("{} no se puede descargar", url.scheme().as_str()));
    }
    let mut loader = ResourceLoader::with_options(options.fetch_options.clone());
    loader.set_allow_file(url.is_file());
    let resource = loader
        .load_checked(url, true)
        .map_err(|error| format!("no se pudo descargar: {error}"))?;
    if resource.bytes.len() > MAX_DOWNLOAD_BYTES {
        return Err(format!(
            "el recurso ocupa {} bytes, más del límite de {}",
            resource.bytes.len(),
            MAX_DOWNLOAD_BYTES
        ));
    }
    Ok(Download {
        url: resource.url.to_string(),
        name: suggested_name(&resource.url),
        content_type: resource.content_type.clone(),
        bytes: resource.bytes.clone(),
    })
}

/// File name to offer for `url`: the last path segment, sanitised.
#[must_use]
pub fn suggested_name(url: &Url) -> String {
    let path = crate::net::url::percent_decode(url.path());
    let last = path.rsplit('/').find(|segment| !segment.is_empty());
    let cleaned: String = last
        .unwrap_or_default()
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-') {
                c
            } else {
                '-'
            }
        })
        .collect();
    let trimmed = cleaned.trim_matches(['.', '-']).to_owned();
    if trimmed.is_empty() {
        "descarga".to_owned()
    } else {
        trimmed
    }
}
