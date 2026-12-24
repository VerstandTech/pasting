//! Local infrastructure adapters for Pasting clients (Desktop & future Mobile FFI):
//! - `SQLite` + FTS5 repositories (`SqliteStore`)
//! - Content-addressed local filesystem blob cache (`FsBlobStore`)
//! - Client-side E2EE `XChaCha20-Poly1305` + Argon2id/HKDF crypto (`XChaCha20Crypto`)
//! - Blocking `HTTP` sync client adapter (`HttpSyncClient`)
//! - SHA-256 verified cross-platform auto-updater (`updater`)

pub mod blob_store;
pub mod crypto;
pub mod http_sync;
pub mod link_preview;
pub mod sqlite;
pub mod updater;

pub use blob_store::FsBlobStore;
pub use crypto::{DerivedKeyBundle, XChaCha20Crypto};
pub use http_sync::HttpSyncClient;
pub use link_preview::{FetchedLinkPreview, fetch_link_preview};
pub use sqlite::SqliteStore;
pub use updater::{
    DEFAULT_UPDATE_MANIFEST_URL, UpdateInfo, UpdateState, apply_verified_update, check_for_update,
    download_and_verify_artifact, is_newer_version, verify_sha256,
};
