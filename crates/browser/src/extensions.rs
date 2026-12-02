//! M10#4 MV3 WebExtension manifest validation and origin/permission-isolated host runtime.

pub mod manifest;
pub mod runtime;

#[cfg(test)]
mod tests;

pub use manifest::{ContentScriptRule, ExtensionError, ExtensionManifest, ExtensionPermission};
pub use runtime::ExtensionHost;
