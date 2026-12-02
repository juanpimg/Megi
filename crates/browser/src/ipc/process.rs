use super::*;
#[cfg(unix)]
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

static SCRATCH_COUNTER: AtomicU64 = AtomicU64::new(0);

pub fn renderer_scratch_dir() -> Result<PathBuf, IpcError> {
    let path = std::env::temp_dir().join(format!(
        "megi-ipc-{}-{}",
        std::process::id(),
        SCRATCH_COUNTER.fetch_add(1, Ordering::Relaxed)
    ));
    std::fs::create_dir_all(&path).map_err(|error| IpcError::Io(error.to_string()))?;
    Ok(path)
}

/// Builds a renderer command with a scrubbed environment and its own process group.
///
/// Plan §Task 3 (T9): only a pinned `PATH` (plus an explicit `RUST_BACKTRACE` override)
/// crosses `execve(2)`, and POSIX process group 0 makes the child its group leader so a
/// watchdog can terminate the whole tree without unsafe FFI.
pub fn renderer_command(
    executable: &Path,
    args: &[String],
    scratch: &Path,
) -> std::process::Command {
    let mut command = std::process::Command::new(executable);
    command.args(args).env_clear().env("PATH", "/usr/bin:/bin");
    if let Ok(backtrace) = std::env::var("RUST_BACKTRACE") {
        command.env("RUST_BACKTRACE", backtrace);
    }
    command
        .current_dir(scratch)
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null());
    #[cfg(unix)]
    command.process_group(0);
    command
}

pub(crate) fn renderer_command_with_network(
    executable: &Path,
    args: &[String],
    scratch: &Path,
    allow_network: bool,
    read_path: Option<&Path>,
) -> std::process::Command {
    let mut command = renderer_command(executable, args, scratch);
    command.env(
        "MEGI_SANDBOX_ALLOW_NETWORK",
        if allow_network { "1" } else { "0" },
    );
    if let Some(path) = read_path {
        command.env("MEGI_SANDBOX_READ_PATH", path);
    }
    command
}

#[cfg(unix)]
pub fn kill_process_group(pid: u32) {
    let _ = std::process::Command::new("/usr/bin/kill")
        .args(["-TERM", &format!("-{pid}")])
        .status();
}

pub(crate) fn decode_validated_response(
    header: &WireHeader,
    response: IpcRenderResponse,
    expected_token: &[u8; 32],
    last_generation: u64,
) -> Result<Validated<IpcRenderResponse>, IpcError> {
    if header.kind != IPC_KIND_RESPONSE {
        return Err(IpcError::Validation(format!(
            "unexpected response kind {}",
            header.kind
        )));
    }
    if header.request_id != response.generation {
        return Err(IpcError::Validation(format!(
            "response request id {} does not match generation {}",
            header.request_id, response.generation
        )));
    }
    if header.site_token != *expected_token {
        return Err(IpcError::Validation(
            "response site token does not match this slot".to_owned(),
        ));
    }
    validate_response(response, last_generation)
        .map_err(|error| IpcError::Validation(error.to_string()))
}

pub(crate) type ValidatedResponse = Result<Validated<IpcRenderResponse>, IpcError>;

fn default_token() -> [u8; 32] {
    crate::site::derive_renderer_token(
        &crate::site::SiteKey::Opaque("renderer"),
        SCRATCH_COUNTER.fetch_add(1, Ordering::Relaxed),
    )
}

pub struct ProcessRenderer {
    child: std::process::Child,
    stdin: std::process::ChildStdin,
    stdout: Option<std::process::ChildStdout>,
    site_token: [u8; 32],

    last_generation: Option<u64>,
}

impl ProcessRenderer {
    pub fn spawn() -> Result<Self, IpcError> {
        let executable =
            std::env::current_exe().map_err(|error| IpcError::Io(error.to_string()))?;
        Self::spawn_with_executable(&executable)
    }

    pub fn spawn_with_executable(executable: &Path) -> Result<Self, IpcError> {
        Self::spawn_with_args(executable, &["--megi-ipc-worker".to_owned()])
    }

    pub fn spawn_with_args(executable: &Path, args: &[String]) -> Result<Self, IpcError> {
        Self::spawn_with_args_with_network(executable, args, true, None)
    }

    pub(crate) fn spawn_with_args_with_network(
        executable: &Path,
        args: &[String],
        allow_network: bool,
        read_path: Option<&Path>,
    ) -> Result<Self, IpcError> {
        Self::spawn_with_args_with_network_and_token(
            executable,
            args,
            allow_network,
            read_path,
            default_token(),
        )
    }

    pub(crate) fn spawn_with_args_with_network_and_token(
        executable: &Path,
        args: &[String],
        allow_network: bool,
        read_path: Option<&Path>,
        site_token: [u8; 32],
    ) -> Result<Self, IpcError> {
        let scratch = renderer_scratch_dir()?;
        let mut child =
            renderer_command_with_network(executable, args, &scratch, allow_network, read_path)
                .spawn()
                .map_err(|error| IpcError::Io(error.to_string()))?;
        let stdin = child
            .stdin
            .take()
            .ok_or_else(|| IpcError::Io("no stdin".to_owned()))?;
        let stdout = child
            .stdout
            .take()
            .ok_or_else(|| IpcError::Io("no stdout".to_owned()))?;
        Ok(Self {
            child,
            stdin,
            stdout: Some(stdout),
            site_token,
            last_generation: None,
        })
    }

    pub fn render(&mut self, request: IpcRenderRequest) -> Result<IpcRenderResponse, IpcError> {
        Ok(self.render_validated(request)?.into_inner())
    }

    pub(crate) fn render_validated(
        &mut self,
        request: IpcRenderRequest,
    ) -> Result<Validated<IpcRenderResponse>, IpcError> {
        self.write_request(&request)?;
        let stdout = self.stdout.as_mut().ok_or_else(|| {
            IpcError::Io("renderer stdout is owned by the reader thread".to_owned())
        })?;
        let (header, response) =
            read_framed_envelope::<_, IpcRenderResponse>(stdout)?.ok_or(IpcError::Truncated)?;

        if let Some(last) = self.last_generation
            && request.generation <= last
        {
            return Err(IpcError::Validation(format!(
                "stale generation {} after {last}",
                request.generation
            )));
        }
        let last = request.generation.saturating_sub(1);
        let validated = decode_validated_response(&header, response, &self.site_token, last)?;
        self.last_generation = Some(validated.inner().generation);
        Ok(validated)
    }

    pub fn spawn_with_reader()
    -> Result<(Self, std::sync::mpsc::Receiver<ValidatedResponse>), IpcError> {
        Self::spawn_with_reader_with_network(true, None)
    }

    pub(crate) fn spawn_with_reader_with_network(
        allow_network: bool,
        read_path: Option<&Path>,
    ) -> Result<(Self, std::sync::mpsc::Receiver<ValidatedResponse>), IpcError> {
        let executable =
            std::env::current_exe().map_err(|error| IpcError::Io(error.to_string()))?;
        Self::spawn_with_reader_from_args_with_network(
            &executable,
            &["--megi-ipc-worker".to_owned()],
            allow_network,
            read_path,
        )
    }

    pub fn spawn_with_reader_from(
        executable: &Path,
    ) -> Result<(Self, std::sync::mpsc::Receiver<ValidatedResponse>), IpcError> {
        Self::spawn_with_reader_from_args(executable, &["--megi-ipc-worker".to_owned()])
    }

    pub fn spawn_with_reader_from_args(
        executable: &Path,
        args: &[String],
    ) -> Result<(Self, std::sync::mpsc::Receiver<ValidatedResponse>), IpcError> {
        Self::spawn_with_reader_from_args_with_network(executable, args, true, None)
    }

    pub(crate) fn spawn_with_reader_from_args_with_network(
        executable: &Path,
        args: &[String],
        allow_network: bool,
        read_path: Option<&Path>,
    ) -> Result<(Self, std::sync::mpsc::Receiver<ValidatedResponse>), IpcError> {
        Self::spawn_with_reader_from_args_with_network_and_token(
            executable,
            args,
            allow_network,
            read_path,
            default_token(),
        )
    }

    pub(crate) fn spawn_with_reader_from_args_with_network_and_token(
        executable: &Path,
        args: &[String],
        allow_network: bool,
        read_path: Option<&Path>,
        site_token: [u8; 32],
    ) -> Result<(Self, std::sync::mpsc::Receiver<ValidatedResponse>), IpcError> {
        let mut renderer = Self::spawn_with_args_with_network_and_token(
            executable,
            args,
            allow_network,
            read_path,
            site_token,
        )?;
        let stdout = renderer
            .stdout
            .take()
            .ok_or_else(|| IpcError::Io("no stdout".to_owned()))?;
        let (sender, receiver) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let mut stdout = stdout;
            let mut last_generation: Option<u64> = None;
            loop {
                let incoming = match read_framed_envelope::<_, IpcRenderResponse>(&mut stdout) {
                    Ok(Some(frame)) => frame,
                    Ok(None) => break,
                    Err(error) => {
                        let _ = sender.send(Err(error));
                        break;
                    }
                };

                let response_generation = incoming.1.generation;
                if let Some(last) = last_generation
                    && response_generation <= last
                {
                    let _ = sender.send(Err(IpcError::Validation(format!(
                        "stale generation {response_generation} after {last}"
                    ))));
                    break;
                }
                let last = response_generation.saturating_sub(1);
                match decode_validated_response(&incoming.0, incoming.1, &site_token, last) {
                    Ok(validated) => {
                        last_generation = Some(validated.inner().generation);
                        if sender.send(Ok(validated)).is_err() {
                            break;
                        }
                    }
                    Err(error) => {
                        let _ = sender.send(Err(error));
                        break;
                    }
                }
            }
        });
        Ok((renderer, receiver))
    }

    pub fn write_request(&mut self, request: &IpcRenderRequest) -> Result<(), IpcError> {
        self.write_request_with_token(request, self.site_token)
    }

    pub(crate) fn write_request_with_token(
        &mut self,
        request: &IpcRenderRequest,
        site_token: [u8; 32],
    ) -> Result<(), IpcError> {
        write_framed_envelope(
            &mut self.stdin,
            IPC_KIND_REQUEST,
            request.generation,
            site_token,
            request,
        )
    }

    pub fn id(&self) -> u32 {
        self.child.id()
    }

    pub fn is_alive(&mut self) -> bool {
        matches!(self.child.try_wait(), Ok(None))
    }

    pub fn kill(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }

    pub(crate) fn kill_group(&mut self) {
        #[cfg(unix)]
        kill_process_group(self.id());
        self.kill();
    }
}

impl Drop for ProcessRenderer {
    fn drop(&mut self) {
        if self.is_alive() {
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }
}

/// Renders `input` in a child process and returns the PNG bytes (ADR-004 phase 3).
/// Useful for the headless screenshot path, where no DOM round-trip is needed.
pub fn render_png_in_process(
    input: &str,
    css_width: u32,
    css_height: u32,
) -> Result<Vec<u8>, IpcError> {
    render_png_in_process_with_options(
        input,
        css_width,
        css_height,
        &megi_webview::render::RenderOptions::default(),
    )
}

pub fn render_png_in_process_with_options(
    input: &str,
    css_width: u32,
    css_height: u32,
    options: &megi_webview::render::RenderOptions,
) -> Result<Vec<u8>, IpcError> {
    let request = IpcRenderRequest {
        generation: 1,
        input: input.to_owned(),
        css_width,
        css_height,
        base_override: None,
        scripting: true,
        find_query: None,
        form_post: None,
        options: IpcRenderOptions::from_render_options(options),
    };
    let allow_network = super::process_pool::request_sandbox_allows_network(&request);
    let read_path = super::process_pool::request_sandbox_read_path(&request);
    let executable = std::env::current_exe().map_err(|error| IpcError::Io(error.to_string()))?;
    let mut renderer = ProcessRenderer::spawn_with_args_with_network(
        &executable,
        &["--megi-ipc-worker".to_owned()],
        allow_network,
        read_path.as_deref(),
    )?;
    let response = renderer.render(request)?;
    renderer.kill();
    if let Some(error) = response.error {
        return Err(IpcError::Io(error));
    }
    Ok(response.png_bytes)
}
