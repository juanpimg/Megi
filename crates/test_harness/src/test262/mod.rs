//! Test262 conformance harness over the real `tc39/test262` tree.
//!
//! The curated smoke cases are gone: cases are upstream files (a pinned subset is
//! vendored under `tests/test262/tree`, the full checkout is read from
//! `MEGI_TEST262_ROOT`) and each one runs with the real harness includes
//! (`assert.js`, `sta.js`, `doneprintHandle.js`, `propertyHelper.js`, ...) plus
//! the `$262` host object. Frontmatter drives strict-mode variants, async
//! completion, negative expectations and skip rules.
//!
//! Documented host gaps (skipped with a reason, never reported as passing):
//! `$262.createRealm`, `$262.detachArrayBuffer`, `$262.gc`, `$262.agent`,
//! `$262.AbstractModuleSource` and `$262.IsHTMLDDA`.

pub mod allowlist;
#[cfg(feature = "js")]
pub(crate) mod async_run;
pub mod frontmatter;
pub mod harness;
pub mod manifest;
#[cfg(feature = "js")]
pub(crate) mod modules;
#[cfg(feature = "js")]
pub(crate) mod negative;
#[cfg(feature = "js")]
mod result;
#[cfg(feature = "js")]
pub mod runner;
#[cfg(feature = "js")]
pub mod summary;
pub mod tree;
