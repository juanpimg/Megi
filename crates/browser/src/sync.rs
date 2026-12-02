//! M10#4 End-to-End Encrypted Profile & Extension Sync (pure-Rust PBKDF2-HMAC-SHA256 + Encrypt-then-MAC).

pub mod crypto;
pub mod profile;

#[cfg(test)]
mod tests;

pub use crypto::{EncryptedSyncEnvelope, SyncError};
pub use profile::{SyncEntry, SyncProfile};
