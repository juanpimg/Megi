#![forbid(unsafe_code)]
#![cfg(target_os = "linux")]

use crate::{SandboxError, SandboxMode};
use landlock::{
    ABI, Access, AccessFs, AccessNet, CompatLevel, Compatible, PathBeneath, PathFd,
    RestrictSelfAttr, Ruleset, RulesetAttr, RulesetCreated, RulesetCreatedAttr, RulesetStatus,
};
use rustix::process::{DumpableBehavior, set_dumpable_behavior};
use std::fmt::Display;
use std::path::{Path, PathBuf};

const ABIS: [ABI; 10] = [
    ABI::V10,
    ABI::V9,
    ABI::V8,
    ABI::V7,
    ABI::V6,
    ABI::V5,
    ABI::V4,
    ABI::V3,
    ABI::V2,
    ABI::V1,
];

fn cause<E: Display>(context: &'static str) -> impl FnOnce(E) -> SandboxError {
    move |error| SandboxError::new(format!("{context}: {error}"))
}

fn build_ruleset(
    abi: ABI,
    allow_network: bool,
    scratch: &Path,
    executable: &Path,
    reads: &[PathBuf],
    all_threads: bool,
) -> Result<RulesetCreated, SandboxError> {
    let file_rights = AccessFs::from_all(abi);
    let scratch_rule = PathBeneath::new(
        PathFd::new(scratch).map_err(cause("scratch path fd"))?,
        file_rights,
    );
    let exec_rule = PathBeneath::new(
        PathFd::new(executable).map_err(cause("executable path fd"))?,
        AccessFs::from_file(abi),
    );
    let mut builder = Ruleset::default()
        .set_compatibility(CompatLevel::HardRequirement)
        .handle_access(file_rights)
        .map_err(cause("landlock fs rights"))?;
    if !allow_network {
        let net_rights = AccessNet::from_all(abi);
        if net_rights.is_empty() {
            return Err(SandboxError::new(
                "kernel ABI cannot restrict network access",
            ));
        }
        builder = builder
            .handle_access(net_rights)
            .map_err(cause("landlock net rights"))?;
    }
    let mut created = builder
        .create()
        .and_then(|ruleset| ruleset.add_rule(scratch_rule))
        .and_then(|ruleset| ruleset.add_rule(exec_rule))
        .map_err(cause("landlock build"))?;
    for path in reads {
        let rights = AccessFs::from_read(abi) & AccessFs::from_file(abi);
        let rule = PathBeneath::new(
            PathFd::new(path).map_err(cause("document path fd"))?,
            rights,
        );
        created = created.add_rule(rule).map_err(cause("document rule"))?;
    }
    if all_threads {
        created = created
            .all_threads(true)
            .map_err(cause("landlock all_threads"))?;
    }
    Ok(created)
}

pub(super) fn resolve_unix_right_supported() -> bool {
    match Ruleset::default()
        .set_compatibility(CompatLevel::HardRequirement)
        .handle_access(AccessFs::ResolveUnix)
    {
        Ok(ruleset) => ruleset.create().is_ok(),
        Err(_) => false,
    }
}

fn enforcement_mode(
    all_threads_requested: bool,
    ruleset_fully_enforced: bool,
    no_new_privs: bool,
    all_threads: bool,
    dumpable: bool,
) -> SandboxMode {
    let thread_scope_ok = !all_threads_requested || all_threads;
    if ruleset_fully_enforced && no_new_privs && thread_scope_ok && dumpable {
        SandboxMode::Enforced
    } else {
        SandboxMode::BestEffort
    }
}

fn ruleset_or_error<T>(chosen: Option<T>) -> Result<T, SandboxError> {
    chosen.ok_or_else(|| {
        SandboxError::new("no Landlock ruleset could be built: renderer has no sandbox")
    })
}

pub(super) fn apply(
    scratch: &Path,
    allow_network: bool,
    reads: &[PathBuf],
) -> Result<SandboxMode, SandboxError> {
    let _ = rustix::thread::set_no_new_privs(true);
    let executable = std::env::current_exe().map_err(cause("current exe"))?;

    let mut chosen = None;
    for all_threads in [true, false] {
        for abi in ABIS {
            match build_ruleset(abi, allow_network, scratch, &executable, reads, all_threads) {
                Ok(ruleset) => {
                    chosen = Some((ruleset, all_threads));
                    break;
                }
                Err(error) => {
                    eprintln!("landlock ABI {abi:?} all_threads={all_threads} unavailable: {error}")
                }
            }
        }
        if chosen.is_some() {
            break;
        }
    }

    let (ruleset, all_threads) = ruleset_or_error(chosen)?;
    let status = ruleset
        .restrict_self()
        .map_err(cause("landlock restrict_self"))?;
    let dumpable = set_dumpable_behavior(DumpableBehavior::NotDumpable).is_ok();

    Ok(enforcement_mode(
        all_threads,
        status.ruleset == RulesetStatus::FullyEnforced,
        status.no_new_privs,
        status.all_threads,
        dumpable,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn abi_probe_is_ordered_and_rights_are_non_empty() {
        assert_eq!(ABIS[0], ABI::V10);
        assert!(!AccessFs::from_all(ABI::V10).is_empty());
        assert!(!AccessNet::from_all(ABI::V10).is_empty());
    }

    #[test]
    fn unix_connect_probe_uses_resolve_unix_right() {
        assert!(AccessFs::from_all(ABI::V9).contains(AccessFs::ResolveUnix));
        assert!(!AccessFs::from_all(ABI::V8).contains(AccessFs::ResolveUnix));
        let _ = resolve_unix_right_supported();
    }

    #[test]
    fn no_ruleset_never_reports_best_effort() {
        let missing = ruleset_or_error(None::<u8>).unwrap_err();
        assert!(
            !missing.message().contains("best-effort"),
            "no ruleset must not be labelled best-effort"
        );
        assert_eq!(ruleset_or_error(Some(7u8)), Ok(7));
    }

    #[test]
    fn enforcement_accepts_single_thread_ruleset_on_pre_v8_kernels() {
        assert_eq!(
            enforcement_mode(false, true, true, false, true),
            SandboxMode::Enforced
        );
        assert_eq!(
            enforcement_mode(true, true, true, false, true),
            SandboxMode::BestEffort
        );
    }
}
