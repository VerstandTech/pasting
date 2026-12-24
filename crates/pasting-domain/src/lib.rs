//! Pure domain layer for Pasting (DDD + Clean Architecture).
//!
//! Contains zero I/O, zero async runtime, and zero UI/OS framework dependencies.

pub mod error;
pub mod events;
pub mod model;
pub mod ports;
pub mod value_objects;

pub use error::{DomainError, DomainResult};
pub use events::DomainEvent;
pub use model::{
    ClipKind, ClipPayload, ClipboardItem, Collection, FileEntry, OutboxEntityKind, OutboxEntry,
    OutboxOperation, PrivacyPolicy, RawClipboardCapture, SourceApp, SyncCursor,
};
pub use value_objects::{
    BlobId, CollectionId, ColorRgba, ContentHash, DeviceId, HlcTimestamp, ItemId,
};
