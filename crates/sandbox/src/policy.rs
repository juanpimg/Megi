//! The single sandbox policy shared by the launcher and the helper.
//!
//! The launcher builds one [`SandboxPolicy`], serializes it with
//! [`SandboxPolicy::launch_env`], and the helper decodes exactly that value with
//! [`SandboxPolicy::from_process_env`] before applying it. Per-OS backends consume the
//! same type, so a grant cannot exist on one side and be missing on the other.

use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};

use crate::SandboxError;

/// Environment key naming the helper role.
pub const ENV_ROLE: &str = "MEGI_SANDBOX_ROLE";
/// Environment key granting network access (`"1"` only; anything else denies).
pub const ENV_ALLOW_NETWORK: &str = "MEGI_SANDBOX_ALLOW_NETWORK";
/// Environment key listing extra capabilities.
pub const ENV_CAPABILITIES: &str = "MEGI_SANDBOX_CAPABILITIES";
/// Environment key with the number of read-only paths that follow.
pub const ENV_READ_COUNT: &str = "MEGI_SANDBOX_READ_COUNT";
/// Environment key with the number of writable paths that follow.
pub const ENV_WRITE_COUNT: &str = "MEGI_SANDBOX_WRITE_COUNT";
const ENV_READ_PREFIX: &str = "MEGI_SANDBOX_READ_";
const ENV_WRITE_PREFIX: &str = "MEGI_SANDBOX_WRITE_";

/// Helper role a policy is written for.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum SandboxRole {
    /// Renderer: paints untrusted documents; needs its executable and runtime reads.
    #[default]
    Renderer,
    /// Network service: fetches resources, so network is allowed but nothing is executed.
    NetworkService,
    /// Image decoder: decodes untrusted bytes, with neither network nor execution.
    ImageDecoder,
}

impl SandboxRole {
    /// Stable lowercase token used in the launch environment and reports.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Renderer => "renderer",
            Self::NetworkService => "network-service",
            Self::ImageDecoder => "image-decoder",
        }
    }

    fn parse(value: &str) -> Option<Self> {
        match value {
            "renderer" => Some(Self::Renderer),
            "network-service" => Some(Self::NetworkService),
            "image-decoder" => Some(Self::ImageDecoder),
            _ => None,
        }
    }

    /// Conservative defaults: network and execution are only granted where the
    /// role needs them, never because a target OS happened to allow them.
    fn defaults(self) -> (bool, SandboxCapabilities) {
        match self {
            Self::Renderer => (
                false,
                SandboxCapabilities::EXECUTE.union(SandboxCapabilities::SYSCTL_READ),
            ),
            Self::NetworkService => (true, SandboxCapabilities::SYSCTL_READ),
            Self::ImageDecoder => (false, SandboxCapabilities::SYSCTL_READ),
        }
    }
}

/// Extra rights a policy grants beyond path access and network.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct SandboxCapabilities(u8);

impl SandboxCapabilities {
    /// No extra capability.
    pub const NONE: Self = Self(0);
    /// May execute the running helper binary.
    pub const EXECUTE: Self = Self(1 << 0);
    /// May read kernel sysctl values (needed by the macOS runtime).
    pub const SYSCTL_READ: Self = Self(1 << 1);

    /// Union of two capability sets.
    #[must_use]
    pub const fn union(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }

    /// True when every capability in `other` is present.
    #[must_use]
    pub const fn contains(self, other: Self) -> bool {
        self.0 & other.0 == other.0
    }

    /// Adds `other` to this set.
    pub fn insert(&mut self, other: Self) {
        self.0 |= other.0;
    }

    /// True when no capability is granted.
    #[must_use]
    pub const fn is_empty(self) -> bool {
        self.0 == 0
    }

    fn encode(self) -> String {
        let mut tokens = Vec::new();
        if self.contains(Self::EXECUTE) {
            tokens.push("execute");
        }
        if self.contains(Self::SYSCTL_READ) {
            tokens.push("sysctl-read");
        }
        tokens.join(",")
    }

    fn parse(value: &str) -> Result<Self, SandboxError> {
        let mut capabilities = Self::NONE;
        for token in value.split(',').filter(|token| !token.is_empty()) {
            let capability = match token {
                "execute" => Self::EXECUTE,
                "sysctl-read" => Self::SYSCTL_READ,
                other => {
                    return Err(SandboxError::new(format!(
                        "unknown sandbox capability: {other}"
                    )));
                }
            };
            capabilities.insert(capability);
        }
        Ok(capabilities)
    }
}

/// Everything a helper needs to know about its isolation, in one owned value.
///
/// The launcher and the helper read the same instance (the helper through
/// [`Self::from_process_env`]), so the readable/writable path sets cannot drift.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SandboxPolicy {
    role: SandboxRole,
    read_paths: Vec<PathBuf>,
    write_paths: Vec<PathBuf>,
    allow_network: bool,
    capabilities: SandboxCapabilities,
}

impl Default for SandboxPolicy {
    fn default() -> Self {
        Self::for_role(SandboxRole::default())
    }
}

impl SandboxPolicy {
    /// Policy with the conservative defaults of `role` and no paths.
    #[must_use]
    pub fn for_role(role: SandboxRole) -> Self {
        let (allow_network, capabilities) = role.defaults();
        Self {
            role,
            read_paths: Vec::new(),
            write_paths: Vec::new(),
            allow_network,
            capabilities,
        }
    }

    /// Renderer policy rooted at `scratch`, the only writable directory.
    #[must_use]
    pub fn renderer(scratch: &Path, allow_network: bool) -> Self {
        Self::for_role(SandboxRole::Renderer)
            .read_write(scratch)
            .allow_network(allow_network)
    }

    /// Grants read-only access to one exact path (never a whole directory implicitly).
    #[must_use]
    pub fn read_only(mut self, path: impl Into<PathBuf>) -> Self {
        let path = path.into();
        if !self.read_paths.contains(&path) {
            self.read_paths.push(path);
        }
        self
    }

    /// Grants read-write access to one path.
    #[must_use]
    pub fn read_write(mut self, path: impl Into<PathBuf>) -> Self {
        let path = path.into();
        if !self.write_paths.contains(&path) {
            self.write_paths.push(path);
        }
        self
    }

    /// Sets whether outbound and inbound network operations are allowed.
    #[must_use]
    pub fn allow_network(mut self, allow: bool) -> Self {
        self.allow_network = allow;
        self
    }

    /// Adds one extra capability to the role defaults.
    #[must_use]
    pub fn with_capability(mut self, capability: SandboxCapabilities) -> Self {
        self.capabilities.insert(capability);
        self
    }

    /// Role this policy was written for.
    #[must_use]
    pub fn role(&self) -> SandboxRole {
        self.role
    }

    /// Exact read-only paths granted by this policy.
    #[must_use]
    pub fn read_paths(&self) -> &[PathBuf] {
        &self.read_paths
    }

    /// Paths granted read-write access by this policy.
    #[must_use]
    pub fn write_paths(&self) -> &[PathBuf] {
        &self.write_paths
    }

    /// Whether network access is allowed.
    #[must_use]
    pub fn allows_network(&self) -> bool {
        self.allow_network
    }

    /// Extra capabilities beyond path access and network.
    #[must_use]
    pub fn capabilities(&self) -> SandboxCapabilities {
        self.capabilities
    }

    /// Environment entries that carry this exact policy to the helper.
    ///
    /// Paths travel as raw `OsString` values, so non-UTF-8 paths survive the boundary.
    #[must_use]
    pub fn launch_env(&self) -> Vec<(OsString, OsString)> {
        let mut env = Vec::with_capacity(5 + self.read_paths.len() + self.write_paths.len());
        env.push((OsString::from(ENV_ROLE), OsString::from(self.role.as_str())));
        env.push((
            OsString::from(ENV_ALLOW_NETWORK),
            OsString::from(if self.allow_network { "1" } else { "0" }),
        ));
        env.push((
            OsString::from(ENV_CAPABILITIES),
            OsString::from(self.capabilities.encode()),
        ));
        env.push((
            OsString::from(ENV_READ_COUNT),
            OsString::from(self.read_paths.len().to_string()),
        ));
        for (index, path) in self.read_paths.iter().enumerate() {
            env.push((
                OsString::from(format!("{ENV_READ_PREFIX}{index}")),
                path.as_os_str().to_owned(),
            ));
        }
        env.push((
            OsString::from(ENV_WRITE_COUNT),
            OsString::from(self.write_paths.len().to_string()),
        ));
        for (index, path) in self.write_paths.iter().enumerate() {
            env.push((
                OsString::from(format!("{ENV_WRITE_PREFIX}{index}")),
                path.as_os_str().to_owned(),
            ));
        }
        env
    }

    /// Decodes the policy produced by [`Self::launch_env`].
    ///
    /// A missing policy marker is an error; missing individual fields fail closed
    /// (network denied, no capabilities) and a count that promises paths which are
    /// absent is rejected instead of silently narrowing the grants.
    pub fn from_launch_env(env: &[(OsString, OsString)]) -> Result<Self, SandboxError> {
        let role_value = lookup(env, ENV_ROLE)
            .ok_or_else(|| SandboxError::new("no sandbox policy in the environment"))?;
        let role_text = role_value
            .to_str()
            .ok_or_else(|| SandboxError::new("sandbox role is not UTF-8"))?;
        let role = SandboxRole::parse(role_text)
            .ok_or_else(|| SandboxError::new(format!("unknown sandbox role: {role_text}")))?;
        let mut policy = Self::for_role(role);

        policy.allow_network = match lookup(env, ENV_ALLOW_NETWORK).and_then(|value| value.to_str())
        {
            Some("1") => true,
            // #2390: fail closed. Missing, "0" and unrecognized values deny network.
            Some("0") | None => false,
            Some(other) => {
                eprintln!("unrecognized {ENV_ALLOW_NETWORK}={other:?}: denying network");
                false
            }
        };
        policy.capabilities = match lookup(env, ENV_CAPABILITIES) {
            Some(value) => {
                let text = value
                    .to_str()
                    .ok_or_else(|| SandboxError::new("sandbox capabilities are not UTF-8"))?;
                SandboxCapabilities::parse(text)?
            }
            None => SandboxCapabilities::NONE,
        };
        policy.read_paths = indexed_paths(env, ENV_READ_COUNT, ENV_READ_PREFIX)?;
        policy.write_paths = indexed_paths(env, ENV_WRITE_COUNT, ENV_WRITE_PREFIX)?;
        Ok(policy)
    }

    /// Reads the policy from this process's environment, as the helper does early
    /// in startup before any untrusted IPC frame is read.
    pub fn from_process_env() -> Result<Self, SandboxError> {
        let env: Vec<(OsString, OsString)> = std::env::vars_os().collect();
        Self::from_launch_env(&env)
    }
}

fn lookup<'a>(env: &'a [(OsString, OsString)], key: &str) -> Option<&'a OsString> {
    env.iter()
        .find(|(name, _)| name.as_os_str() == OsStr::new(key))
        .map(|(_, value)| value)
}

fn indexed_paths(
    env: &[(OsString, OsString)],
    count_key: &str,
    prefix: &str,
) -> Result<Vec<PathBuf>, SandboxError> {
    let count = match lookup(env, count_key) {
        None => 0,
        Some(value) => value
            .to_str()
            .ok_or_else(|| SandboxError::new(format!("{count_key} is not UTF-8")))?
            .parse::<usize>()
            .map_err(|error| SandboxError::new(format!("invalid {count_key}: {error}")))?,
    };
    let mut paths = Vec::with_capacity(count);
    for index in 0..count {
        let key = format!("{prefix}{index}");
        let value = lookup(env, &key).ok_or_else(|| {
            SandboxError::new(format!("missing {key} for the declared {count_key}"))
        })?;
        if value.is_empty() {
            return Err(SandboxError::new(format!("empty path in {key}")));
        }
        paths.push(PathBuf::from(value));
    }
    Ok(paths)
}
