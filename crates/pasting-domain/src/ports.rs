use chrono::{DateTime, Utc};

use crate::error::DomainResult;
use crate::model::{
    ClipKind, ClipboardItem, Collection, OutboxEntityKind, OutboxEntry, OutboxOperation,
    RawClipboardCapture, SourceApp, SyncCursor,
};
use crate::value_objects::{BlobId, CollectionId, ContentHash, HlcTimestamp, ItemId};

/// Query parameters for searching and filtering clipboard history.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct HistoryFilter {
    pub query: Option<String>,
    pub collection_id: Option<CollectionId>,
    pub kind: Option<ClipKind>,
    pub pinned_only: bool,
    pub limit: usize,
    pub offset: usize,
}

impl HistoryFilter {
    pub fn recent(limit: usize) -> Self {
        Self {
            limit,
            ..Self::default()
        }
    }
}

/// Persistence port for `ClipboardItem` aggregates.
pub trait ItemRepository: Send + Sync {
    fn save(&self, item: &ClipboardItem) -> DomainResult<()>;
    fn find_by_id(&self, id: ItemId) -> DomainResult<Option<ClipboardItem>>;
    fn find_active_by_hash(&self, hash: &ContentHash) -> DomainResult<Option<ClipboardItem>>;
    fn search(&self, filter: &HistoryFilter) -> DomainResult<Vec<ClipboardItem>>;
    fn prune_unpinned_older_than(&self, max_items: usize) -> DomainResult<usize>;
}

/// Persistence port for user collections / pinboards.
pub trait CollectionRepository: Send + Sync {
    fn save(&self, collection: &Collection) -> DomainResult<()>;
    fn find_by_id(&self, id: CollectionId) -> DomainResult<Option<Collection>>;
    fn list_active(&self) -> DomainResult<Vec<Collection>>;
}

/// Content-addressed binary storage port (local FS on client, Cloudflare R2 on server).
pub trait BlobStore: Send + Sync {
    fn put(&self, bytes: &[u8]) -> DomainResult<BlobId>;
    fn get(&self, id: &BlobId) -> DomainResult<Option<Vec<u8>>>;
    fn exists(&self, id: &BlobId) -> DomainResult<bool>;
    fn delete(&self, id: &BlobId) -> DomainResult<()>;
}

/// Durable local outbox + sync cursor persistence for offline-first delta sync.
pub trait OutboxRepository: Send + Sync {
    fn enqueue(
        &self,
        entity_kind: OutboxEntityKind,
        entity_id: &str,
        operation: OutboxOperation,
        payload_json: &str,
        hlc: &HlcTimestamp,
        now: DateTime<Utc>,
    ) -> DomainResult<()>;

    fn pending(&self, limit: usize) -> DomainResult<Vec<OutboxEntry>>;
    fn mark_acked(&self, ids: &[i64]) -> DomainResult<()>;
    fn get_sync_cursor(&self) -> DomainResult<SyncCursor>;
    fn set_sync_cursor(&self, cursor: SyncCursor) -> DomainResult<()>;
}

/// Authenticated encryption port (`XChaCha20-Poly1305` implementation lives in `pasting-infra-local`).
pub trait CryptoEnvelope: Send + Sync {
    fn key_id(&self) -> &str;
    fn encrypt(&self, plaintext: &[u8], aad: &[u8]) -> DomainResult<([u8; 24], Vec<u8>)>;
    fn decrypt(&self, nonce: &[u8; 24], ciphertext: &[u8], aad: &[u8]) -> DomainResult<Vec<u8>>;
}

/// OS clipboard bridge implemented per platform (macOS `NSPasteboard`, iOS `UIPasteboard`, etc.).
pub trait ClipboardSource: Send + Sync {
    fn write_plain_text(&self, text: &str) -> DomainResult<()>;
    fn write_rich_bytes(&self, format: &str, rich: &[u8], plain_fallback: &str) -> DomainResult<()>;
    fn write_image_png(&self, png_bytes: &[u8]) -> DomainResult<()>;
    fn trigger_paste(&self) -> DomainResult<()>;
    fn read_snapshot(&self) -> DomainResult<Option<RawClipboardCapture>>;
}

/// OS frontmost application inspector for source app attribution and icon caching.
pub trait AppInspector: Send + Sync {
    fn frontmost_app(&self) -> DomainResult<Option<SourceApp>>;
}

/// Time source abstraction enabling deterministic tests without sleeps.
pub trait Clock: Send + Sync {
    fn now(&self) -> DateTime<Utc>;
}

/// Default wall clock using `Utc::now()`.
#[derive(Debug, Default, Clone, Copy)]
pub struct SystemClock;

impl Clock for SystemClock {
    fn now(&self) -> DateTime<Utc> {
        Utc::now()
    }
}
