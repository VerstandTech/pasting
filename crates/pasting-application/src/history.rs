use std::sync::{Arc, Mutex};

use pasting_domain::ports::{
    BlobStore, ClipboardSource, Clock, CollectionRepository, HistoryFilter, ItemRepository,
    OutboxRepository,
};
use pasting_domain::{
    BlobId, ClipPayload, ClipboardItem, Collection, CollectionId, DeviceId, DomainError,
    DomainResult, HlcTimestamp, ItemId, OutboxEntityKind, OutboxOperation,
};

/// Queries local history with instant FTS5 search and filter pills.
pub struct SearchHistoryUseCase {
    items: Arc<dyn ItemRepository>,
}

impl SearchHistoryUseCase {
    pub fn new(items: Arc<dyn ItemRepository>) -> Self {
        Self { items }
    }

    pub fn execute(&self, filter: &HistoryFilter) -> DomainResult<Vec<ClipboardItem>> {
        self.items.search(filter)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PasteMode {
    /// Restore full original representation (rich text, image, link, code, etc.).
    Original,
    /// `Shift+Enter`: strip formatting and paste plain text only.
    PlainTextOnly,
}

/// Restores an item to the OS pasteboard, optionally bumps recency, and triggers paste.
pub struct PasteItemUseCase {
    items: Arc<dyn ItemRepository>,
    blobs: Arc<dyn BlobStore>,
    clipboard: Arc<dyn ClipboardSource>,
    clock: Arc<dyn Clock>,
    device_id: DeviceId,
    last_hlc: Mutex<Option<HlcTimestamp>>,
}

impl PasteItemUseCase {
    pub fn new(
        items: Arc<dyn ItemRepository>,
        blobs: Arc<dyn BlobStore>,
        clipboard: Arc<dyn ClipboardSource>,
        clock: Arc<dyn Clock>,
        device_id: DeviceId,
    ) -> Self {
        Self {
            items,
            blobs,
            clipboard,
            clock,
            device_id,
            last_hlc: Mutex::new(None),
        }
    }

    pub fn execute(&self, item_id: ItemId, mode: PasteMode) -> DomainResult<ClipboardItem> {
        let mut item = self
            .items
            .find_by_id(item_id)?
            .ok_or(DomainError::ItemNotFound(item_id))?;

        match (&item.payload, mode) {
            (_, PasteMode::PlainTextOnly) => {
                self.clipboard
                    .write_plain_text(&item.payload.searchable_text())?;
            }
            (
                ClipPayload::PlainText { text, .. } | ClipPayload::Code { text, .. },
                PasteMode::Original,
            ) => {
                self.clipboard.write_plain_text(text)?;
            }
            (ClipPayload::Link { url, .. }, PasteMode::Original) => {
                self.clipboard.write_plain_text(url)?;
            }
            (ClipPayload::Color { raw, .. }, PasteMode::Original) => {
                self.clipboard.write_plain_text(raw)?;
            }
            (
                ClipPayload::RichText {
                    plain_text,
                    rich_blob_id,
                    format,
                },
                PasteMode::Original,
            ) => {
                if let Some(rich_bytes) = self.blobs.get(rich_blob_id)? {
                    self.clipboard
                        .write_rich_bytes(format, &rich_bytes, plain_text)?;
                } else {
                    self.clipboard.write_plain_text(plain_text)?;
                }
            }
            (ClipPayload::Image { blob_id, .. }, PasteMode::Original) => {
                let bytes = self
                    .blobs
                    .get(blob_id)?
                    .ok_or_else(|| DomainError::BlobNotFound(blob_id.clone()))?;
                self.clipboard.write_image_png(&bytes)?;
            }
            (ClipPayload::Files { entries }, PasteMode::Original) => {
                let joined = entries
                    .iter()
                    .map(|e| e.path.as_str())
                    .collect::<Vec<_>>()
                    .join("\n");
                self.clipboard.write_plain_text(&joined)?;
            }
        }

        let now = self.clock.now();
        let hlc = {
            let mut guard = self.last_hlc.lock().expect("hlc mutex poisoned");
            let next = HlcTimestamp::tick(
                guard.as_ref().or(Some(&item.hlc)),
                now.timestamp_millis(),
                self.device_id.clone(),
            );
            *guard = Some(next.clone());
            next
        };

        item.bump_recency(now, hlc);
        self.items.save(&item)?;
        self.clipboard.trigger_paste()?;

        Ok(item)
    }
}

/// Pinning, deleting (tombstones), and collection / pinboard management.
pub struct ManageItemsUseCase {
    items: Arc<dyn ItemRepository>,
    collections: Arc<dyn CollectionRepository>,
    outbox: Arc<dyn OutboxRepository>,
    clock: Arc<dyn Clock>,
    device_id: DeviceId,
    last_hlc: Mutex<Option<HlcTimestamp>>,
}

impl ManageItemsUseCase {
    pub fn new(
        items: Arc<dyn ItemRepository>,
        collections: Arc<dyn CollectionRepository>,
        outbox: Arc<dyn OutboxRepository>,
        clock: Arc<dyn Clock>,
        device_id: DeviceId,
    ) -> Self {
        Self {
            items,
            collections,
            outbox,
            clock,
            device_id,
            last_hlc: Mutex::new(None),
        }
    }

    pub fn set_pinned(&self, item_id: ItemId, pinned: bool) -> DomainResult<ClipboardItem> {
        let mut item = self
            .items
            .find_by_id(item_id)?
            .ok_or(DomainError::ItemNotFound(item_id))?;
        let now = self.clock.now();
        let hlc = self.next_hlc(Some(&item.hlc), now.timestamp_millis());
        item.set_pinned(pinned, now, hlc.clone());
        self.items.save(&item)?;
        self.enqueue_item(&item, OutboxOperation::Upsert, &hlc, now)?;
        Ok(item)
    }

    pub fn delete_item(&self, item_id: ItemId) -> DomainResult<()> {
        let mut item = self
            .items
            .find_by_id(item_id)?
            .ok_or(DomainError::ItemNotFound(item_id))?;
        let now = self.clock.now();
        let hlc = self.next_hlc(Some(&item.hlc), now.timestamp_millis());
        item.soft_delete(now, hlc.clone());
        self.items.save(&item)?;
        self.enqueue_item(&item, OutboxOperation::Delete, &hlc, now)?;
        Ok(())
    }

    pub fn create_collection(
        &self,
        name: impl Into<String>,
        color_hex: impl Into<String>,
        sort_order: i32,
    ) -> DomainResult<Collection> {
        let now = self.clock.now();
        let hlc = self.next_hlc(None, now.timestamp_millis());
        let collection = Collection::new(name, color_hex, sort_order, now, hlc.clone())?;
        self.collections.save(&collection)?;
        self.enqueue_collection(&collection, OutboxOperation::Upsert, &hlc, now)?;
        Ok(collection)
    }

    pub fn assign_collection(
        &self,
        item_id: ItemId,
        collection_id: CollectionId,
    ) -> DomainResult<ClipboardItem> {
        if self.collections.find_by_id(collection_id)?.is_none() {
            return Err(DomainError::CollectionNotFound(collection_id));
        }
        let mut item = self
            .items
            .find_by_id(item_id)?
            .ok_or(DomainError::ItemNotFound(item_id))?;
        let now = self.clock.now();
        let hlc = self.next_hlc(Some(&item.hlc), now.timestamp_millis());
        if item.assign_collection(collection_id, now, hlc.clone()) {
            self.items.save(&item)?;
            self.enqueue_item(&item, OutboxOperation::Upsert, &hlc, now)?;
        }
        Ok(item)
    }

    pub fn list_collections(&self) -> DomainResult<Vec<Collection>> {
        self.collections.list_active()
    }

    /// Attaches fetched `OpenGraph` metadata (`title`, `description`, `favicon`, `og:image`)
    /// to an existing Link clip without changing its `updated_at` history sort position.
    pub fn enrich_link_metadata(
        &self,
        item_id: ItemId,
        new_title: Option<String>,
        new_description: Option<String>,
        new_favicon: Option<BlobId>,
        new_og_image: Option<BlobId>,
    ) -> DomainResult<Option<ClipboardItem>> {
        let Some(mut item) = self.items.find_by_id(item_id)? else {
            return Ok(None);
        };
        if item.is_deleted() {
            return Ok(None);
        }

        let ClipPayload::Link {
            title,
            description,
            favicon_blob_id,
            og_image_blob_id,
            ..
        } = &mut item.payload
        else {
            return Ok(None);
        };

        let mut changed = false;
        if title.is_none() && new_title.is_some() {
            *title = new_title;
            changed = true;
        }
        if description.is_none() && new_description.is_some() {
            *description = new_description;
            changed = true;
        }
        if favicon_blob_id.is_none() && new_favicon.is_some() {
            *favicon_blob_id = new_favicon;
            changed = true;
        }
        if og_image_blob_id.is_none() && new_og_image.is_some() {
            *og_image_blob_id = new_og_image;
            changed = true;
        }

        if !changed {
            return Ok(Some(item));
        }

        let now = self.clock.now();
        let hlc = self.next_hlc(Some(&item.hlc), now.timestamp_millis());
        item.hlc = hlc.clone();
        self.items.save(&item)?;
        self.enqueue_item(&item, OutboxOperation::Upsert, &hlc, now)?;
        Ok(Some(item))
    }

    fn next_hlc(&self, reference: Option<&HlcTimestamp>, now_ms: i64) -> HlcTimestamp {
        let mut guard = self.last_hlc.lock().expect("hlc mutex poisoned");
        let base = match (guard.as_ref(), reference) {
            (Some(a), Some(b)) => Some(if a >= b { a } else { b }),
            (Some(a), None) => Some(a),
            (None, Some(b)) => Some(b),
            (None, None) => None,
        };
        let next = HlcTimestamp::tick(base, now_ms, self.device_id.clone());
        *guard = Some(next.clone());
        next
    }

    fn enqueue_item(
        &self,
        item: &ClipboardItem,
        operation: OutboxOperation,
        hlc: &HlcTimestamp,
        now: chrono::DateTime<chrono::Utc>,
    ) -> DomainResult<()> {
        let payload_json = serde_json::to_string(item)
            .map_err(|err| DomainError::Storage(format!("serialize item failed: {err}")))?;
        self.outbox.enqueue(
            OutboxEntityKind::ClipboardItem,
            &item.id.to_string(),
            operation,
            &payload_json,
            hlc,
            now,
        )
    }

    fn enqueue_collection(
        &self,
        collection: &Collection,
        operation: OutboxOperation,
        hlc: &HlcTimestamp,
        now: chrono::DateTime<chrono::Utc>,
    ) -> DomainResult<()> {
        let payload_json = serde_json::to_string(collection)
            .map_err(|err| DomainError::Storage(format!("serialize collection failed: {err}")))?;
        self.outbox.enqueue(
            OutboxEntityKind::Collection,
            &collection.id.to_string(),
            operation,
            &payload_json,
            hlc,
            now,
        )
    }
}
