use std::path::PathBuf;
use std::process::{Command, Stdio};

use megi_webview::render::RenderOutput;

use super::permissions::{Capability, PermissionBroker, PermissionDecision, PermissionState};
use crate::platform::find_executable;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PrintBackendKind {
    CupsLp,
    MacOsLpr,
    WindowsShellPrint,
    HeadlessPdf,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PrintRequest {
    pub title: String,
    pub pdf_output_path: Option<PathBuf>,
    pub headless: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PrintOutcome {
    WrotePdf { path: PathBuf, bytes: usize },
    SentToSpooler { path: PathBuf },
    Denied,
    Cancelled,
}

#[derive(Clone, Debug)]
pub struct OsPrinter {
    backend: PrintBackendKind,
    binary: Option<PathBuf>,
}

impl OsPrinter {
    pub fn detect() -> Self {
        #[cfg(target_os = "linux")]
        {
            if let Some(bin) = find_executable("lp") {
                return Self::with_backend_binary(PrintBackendKind::CupsLp, bin);
            }
            if let Some(bin) = find_executable("lpr") {
                return Self::with_backend_binary(PrintBackendKind::MacOsLpr, bin);
            }
        }
        #[cfg(target_os = "macos")]
        {
            if let Some(bin) = find_executable("lpr") {
                return Self::with_backend_binary(PrintBackendKind::MacOsLpr, bin);
            }
        }
        #[cfg(target_os = "windows")]
        {
            if let Some(bin) = find_executable("powershell") {
                return Self::with_backend_binary(PrintBackendKind::WindowsShellPrint, bin);
            }
        }
        let _ = find_executable;
        Self::headless()
    }

    pub const fn headless() -> Self {
        Self {
            backend: PrintBackendKind::HeadlessPdf,
            binary: None,
        }
    }

    pub const fn with_backend_binary(backend: PrintBackendKind, binary: PathBuf) -> Self {
        Self {
            backend,
            binary: Some(binary),
        }
    }

    pub const fn backend_kind(&self) -> PrintBackendKind {
        self.backend
    }

    pub fn print_rendered_document(
        &self,
        broker: &mut PermissionBroker,
        origin: &str,
        output: &RenderOutput,
        req: &PrintRequest,
        prompt: impl FnOnce() -> PermissionDecision,
    ) -> PrintOutcome {
        if broker.request(origin, Capability::Printing, prompt) != PermissionState::Granted {
            return PrintOutcome::Denied;
        }
        let pdf_path = req.pdf_output_path.clone().unwrap_or_else(|| {
            std::env::temp_dir().join(format!("megi-print-{}.pdf", std::process::id()))
        });

        let Ok(info) = crate::pdf::write_pdf_for_output(output, &pdf_path) else {
            return PrintOutcome::Cancelled;
        };

        if req.headless || self.backend == PrintBackendKind::HeadlessPdf {
            return PrintOutcome::WrotePdf {
                path: info.path,
                bytes: info.pdf_bytes,
            };
        }

        let Some(bin) = &self.binary else {
            return PrintOutcome::WrotePdf {
                path: info.path,
                bytes: info.pdf_bytes,
            };
        };

        let clean_title = sanitize_job_title(&req.title);
        let status = match self.backend {
            PrintBackendKind::CupsLp => Command::new(bin)
                .args(["-t", &clean_title, "--"])
                .arg(&info.path)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status(),
            PrintBackendKind::MacOsLpr => Command::new(bin)
                .arg(&info.path)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status(),
            PrintBackendKind::WindowsShellPrint => Command::new(bin)
                .args([
                    "-NoProfile",
                    "-Command",
                    "Start-Process -FilePath $env:MEGI_PRINT_PDF -Verb Print -Wait",
                ])
                .env("MEGI_PRINT_PDF", &info.path)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status(),
            PrintBackendKind::HeadlessPdf => {
                return PrintOutcome::WrotePdf {
                    path: info.path,
                    bytes: info.pdf_bytes,
                };
            }
        };

        match status {
            Ok(s) if s.success() => PrintOutcome::SentToSpooler { path: info.path },
            _ => PrintOutcome::WrotePdf {
                path: info.path,
                bytes: info.pdf_bytes,
            },
        }
    }
}

fn sanitize_job_title(title: &str) -> String {
    let cleaned: String = title
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .take(96)
        .collect();
    let trimmed = cleaned.trim();
    if trimmed.is_empty() {
        "Megi Document".to_owned()
    } else {
        trimmed.to_owned()
    }
}
