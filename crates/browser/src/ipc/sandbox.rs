//! M3#4: worker-side sandbox setup and the enforce level reported to the parent.
//!
//! The parent builds one [`SandboxPolicy`] and serializes it into the child
//! environment; the child decodes that exact value and applies it. No unsafe
//! `pre_exec` hook is involved. In-memory stream tests never call this module.

use super::IpcRenderRequest;
use megi_sandbox::{ENV_ALLOW_NETWORK, SandboxMode, SandboxPolicy};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

static RENDERER_SANDBOX_MODE: OnceLock<SandboxMode> = OnceLock::new();

/// Applies the launcher's policy to the calling process before it reads any IPC frame.
///
/// The policy arrives through the environment, so the helper enforces exactly the
/// grants the launcher computed. A launcher that omitted the policy (manual
/// `--megi-ipc-worker` run) falls back to the historical scratch-only policy.
pub(super) fn enforce_worker_sandbox(scratch: &Path, allow_network: bool) {
    let policy = SandboxPolicy::from_process_env().unwrap_or_else(|error| {
        eprintln!("sandbox policy unavailable: {error}; using conservative defaults");
        SandboxPolicy::renderer(scratch, allow_network)
    });
    // A launcher always grants the scratch directory. When an older launcher (or a
    // manual run) omits it, keep the historical cwd grant instead of losing writes.
    let policy = if policy.write_paths().is_empty() {
        policy.read_write(scratch)
    } else {
        policy
    };
    match megi_sandbox::apply_sandbox(&policy) {
        Ok(mode) => {
            let _ = RENDERER_SANDBOX_MODE.set(mode);
        }
        Err(error) => eprintln!("sandbox unavailable: {error}"),
    }
}

/// Level visible in `IpcRenderResponse`; `unsupported` when no worker was sandboxed.
pub(super) fn reported_sandbox_mode() -> &'static str {
    RENDERER_SANDBOX_MODE
        .get()
        .map(|mode| mode.as_str())
        .unwrap_or("unsupported")
}

/// #2390: fail-closed network policy for the legacy no-policy path. Only the exact
/// token `"1"` grants network rights; a missing launcher variable, `"0"` or any
/// unrecognized value denies them (the Landlock ruleset handles the denial).
pub(super) fn allow_network_from_env(value: Option<&str>) -> bool {
    match value {
        Some("1") => true,
        Some("0") | None => false,
        Some(other) => {
            eprintln!("unrecognized {ENV_ALLOW_NETWORK}={other:?}: denying network");
            false
        }
    }
}

/// Network policy decided per slot before the renderer is spawned (M3#4): network is
/// needed only when the effective document URL uses a network scheme. Data/file documents
/// get a Landlock network deny. `base_override` wins for patched DOM, as with site keys.
pub fn request_sandbox_allows_network(request: &IpcRenderRequest) -> bool {
    let url = request.base_override.as_deref().unwrap_or(&request.input);
    url.starts_with("http://") || url.starts_with("https://")
}

/// Exact local document file the worker may read, when the request names one. Only an
/// existing plain path qualifies: URLs and inline documents need no filesystem grant, and
/// no enclosing directory is ever widened.
pub fn request_sandbox_read_path(request: &IpcRenderRequest) -> Option<PathBuf> {
    let input = request.base_override.as_deref().unwrap_or(&request.input);
    let plain = match input.strip_prefix("file://") {
        Some(url_path) => percent_decode(url_path),
        None if input.contains("://") || input.starts_with("data:") => return None,
        None => input.to_owned(),
    };
    let path = PathBuf::from(plain);
    path.is_file().then_some(path)
}

fn percent_decode(value: &str) -> String {
    let bytes = value.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%'
            && index + 2 < bytes.len()
            && let (Some(hi), Some(lo)) = (
                (bytes[index + 1] as char).to_digit(16),
                (bytes[index + 2] as char).to_digit(16),
            )
        {
            out.push((hi * 16 + lo) as u8);
            index += 3;
        } else {
            out.push(bytes[index]);
            index += 1;
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn request(input: &str) -> IpcRenderRequest {
        IpcRenderRequest {
            generation: 1,
            input: input.to_owned(),
            css_width: 320,
            css_height: 200,
            base_override: None,
            scripting: false,
            find_query: None,
            form_post: None,
            options: Default::default(),
        }
    }

    #[test]
    fn network_policy_fails_closed_when_variable_is_missing_or_unrecognized() {
        // #2390: a security boundary must deny by default. Only the explicit "1"
        // token grants network; "false", empty and a missing launcher variable deny.
        assert!(allow_network_from_env(Some("1")));
        assert!(!allow_network_from_env(Some("0")));
        assert!(!allow_network_from_env(Some("false")));
        assert!(!allow_network_from_env(Some("")));
        assert!(!allow_network_from_env(None));
    }

    #[test]
    fn launch_and_helper_policies_carry_the_same_path_set() {
        // The launcher's policy is serialized into the child environment and the
        // helper decodes it: readable/writable sets cannot drift between sides.
        let scratch = PathBuf::from("/tmp/megi-slot");
        let document = std::env::current_exe().expect("current exe");
        let request = request(&format!("file://{}", document.display()));

        let mut launch =
            SandboxPolicy::renderer(&scratch, request_sandbox_allows_network(&request));
        if let Some(path) = request_sandbox_read_path(&request) {
            launch = launch.read_only(path);
        }
        let helper = SandboxPolicy::from_launch_env(&launch.launch_env()).expect("helper policy");

        assert_eq!(helper, launch);
        assert_eq!(helper.read_paths(), launch.read_paths());
        assert_eq!(helper.write_paths(), launch.write_paths());
        assert_eq!(helper.allows_network(), launch.allows_network());
    }
}
