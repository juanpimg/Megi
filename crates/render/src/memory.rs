//! Process memory facts exposed by the renderer.

/// Peak resident set size in bytes.
///
/// Linux exposes `VmHWM` in `/proc/self/status`; other platforms return 0 until their
/// platform counter is wired. Sampling this is cheap (one small read) and gives the audit a
/// number for the class of failures that used to end in an OOM kill.
#[must_use]
pub fn peak_rss_bytes() -> u64 {
    #[cfg(target_os = "linux")]
    {
        let Ok(status) = std::fs::read_to_string("/proc/self/status") else {
            return 0;
        };
        parse_vm_hwm(&status).unwrap_or(0)
    }
    #[cfg(not(target_os = "linux"))]
    0
}

/// Parses the `VmHWM: <n> kB` line from `/proc/self/status`.
#[cfg(any(target_os = "linux", test))]
fn parse_vm_hwm(status: &str) -> Option<u64> {
    let line = status
        .lines()
        .find(|line| line.starts_with("VmHWM:"))?
        .trim_start_matches("VmHWM:")
        .trim();
    let kib: u64 = line.split_whitespace().next()?.parse().ok()?;
    kib.checked_mul(1024)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_the_peak_line() {
        assert_eq!(
            parse_vm_hwm("Name:\tmegi\nVmHWM:\t  1234 kB\n"),
            Some(1_263_616)
        );
        assert_eq!(parse_vm_hwm("VmRSS:\t10 kB\n"), None);
        assert_eq!(parse_vm_hwm(""), None);
    }
}
