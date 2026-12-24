//! Local infrastructure adapters for Pasting clients (Desktop & future Mobile FFI):
//! - `SQLite` + FTS5 repositories (`SqliteStore`)
//! - Content-addressed local filesystem blob cache (`FsBlobStore`)
//! - Client-side E2EE `XChaCha20-Poly1305` + Argon2id/HKDF crypto (`XChaCha20Crypto`)

pub mod blob_store;
pub mod crypto;
pub mod sqlite;

pub use blob_store::FsBlobStore;
pub use crypto::{DerivedKeyBundle, XChaCha20Crypto};
pub use sqlite::SqliteStore;
