use std::sync::{Arc, Mutex};

use pasting_domain::ports::{BlobStore, Clock, ItemRepository, OutboxRepository};
use pasting_domain::{
    ClipPayload, ClipboardItem, ContentHash, DeviceId, DomainError, DomainResult, HlcTimestamp,
    OutboxEntityKind, OutboxOperation, PrivacyPolicy, RawClipboardCapture,
};

use crate::classifier::classify_text;

/// Static identity of the local device executing use cases.
#[derive(Debug, Clone)]
pub struct DeviceContext {
    pub device_id: DeviceId,
    pub device_name: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CaptureOutcome {
    Captured(ClipboardItem),
    Deduplicated(ClipboardItem),
    Ignored,
}

/// Handles clipboard capture: privacy filtering, classification, blob storage,
/// deduplication, persistence, and sync outbox recording.
pub struct CaptureClipUseCase {
    items: Arc<dyn ItemRepository>,
    blobs: Arc<dyn BlobStore>,
    outbox: Arc<dyn OutboxRepository>,
    clock: Arc<dyn Clock>,
    device: DeviceContext,
    policy: PrivacyPolicy,
    last_hlc: Mutex<Option<HlcTimestamp>>,
}

impl CaptureClipUseCase {
    pub fn new(
        items: Arc<dyn ItemRepository>,
        blobs: Arc<dyn BlobStore>,
        outbox: Arc<dyn OutboxRepository>,
        clock: Arc<dyn Clock>,
        device: DeviceContext,
        policy: PrivacyPolicy,
    ) -> Self {
        Self {
            items,
            blobs,
            outbox,
            clock,
            device,
            policy,
            last_hlc: Mutex::new(None),
        }
    }

    pub fn execute(&self, capture: RawClipboardCapture) -> DomainResult<CaptureOutcome> {
        if self.policy.should_ignore(&capture) {
            return Ok(CaptureOutcome::Ignored);
        }

        let Some((content_hash, payload)) = self.build_payload(&capture)? else {
            return Ok(CaptureOutcome::Ignored);
        };

        let now = self.clock.now();
        let hlc = self.next_hlc(now.timestamp_millis());

        if let Some(mut existing) = self.items.find_active_by_hash(&content_hash)? {
            existing.bump_recency(now, hlc.clone());
            self.items.save(&existing)?;
            self.enqueue_item(&existing, OutboxOperation::Upsert, &hlc, now)?;
            return Ok(CaptureOutcome::Deduplicated(existing));
        }

        let item = ClipboardItem::capture(
            content_hash,
            payload,
            capture.source_app,
            self.device.device_id.clone(),
            self.device.device_name.clone(),
            now,
            hlc.clone(),
        );

        self.items.save(&item)?;
        self.enqueue_item(&item, OutboxOperation::Upsert, &hlc, now)?;

        Ok(CaptureOutcome::Captured(item))
    }

    fn build_payload(
        &self,
        capture: &RawClipboardCapture,
    ) -> DomainResult<Option<(ContentHash, ClipPayload)>> {
        // Priority 1: Copied files
        if !capture.files.is_empty() {
            let hash_input = capture
                .files
                .iter()
                .map(|f| f.path.as_str())
                .collect::<Vec<_>>()
                .join("\0");
            let hash = ContentHash::from_bytes(hash_input.as_bytes());
            return Ok(Some((
                hash,
                ClipPayload::Files {
                    entries: capture.files.clone(),
                },
            )));
        }

        // Priority 2: Image PNG bytes
        if let Some((png_bytes, width, height)) = capture.image_png.as_ref() {
            if png_bytes.is_empty() || png_bytes.len() > self.policy.max_image_bytes {
                return Ok(None);
            }
            let blob_id = self.blobs.put(png_bytes)?;
            let hash = ContentHash::from_bytes(png_bytes);
            return Ok(Some((
                hash,
                ClipPayload::Image {
                    blob_id,
                    thumb_blob_id: None,
                    width: *width,
                    height: *height,
                    mime_type: "image/png".into(),
                    size_bytes: png_bytes.len() as u64,
                },
            )));
        }

        // Priority 3: Semantic plain-text types (Color, Link, Code) take precedence over HTML/RTF
        // wrappers that browsers, editors, and chat apps routinely attach alongside copied text.
        if let Some(text) = capture.plain_text.as_ref()
            && !text.trim().is_empty()
            && text.len() <= self.policy.max_text_bytes
        {
            let classified = classify_text(text);
            if !matches!(classified, ClipPayload::PlainText { .. }) {
                let hash = ContentHash::from_bytes(text.trim().as_bytes());
                return Ok(Some((hash, classified)));
            }
        }

        // Priority 4: Rich text (HTML / RTF) for formatted prose with plain fallback
        if let (Some((format, rich_bytes)), Some(plain)) =
            (capture.rich_bytes.as_ref(), capture.plain_text.as_ref())
            && !plain.trim().is_empty()
            && rich_bytes.len() <= self.policy.max_text_bytes
        {
            let rich_blob_id = self.blobs.put(rich_bytes)?;
            let hash = ContentHash::from_bytes(rich_bytes);
            return Ok(Some((
                hash,
                ClipPayload::RichText {
                    plain_text: plain.clone(),
                    rich_blob_id,
                    format: format.clone(),
                },
            )));
        }

        // Priority 5: Plain text
        if let Some(text) = capture.plain_text.as_ref() {
            if text.trim().is_empty() || text.len() > self.policy.max_text_bytes {
                return Ok(None);
            }
            let hash = ContentHash::from_bytes(text.as_bytes());
            let payload = classify_text(text);
            return Ok(Some((hash, payload)));
        }

        Ok(None)
    }

    fn next_hlc(&self, now_ms: i64) -> HlcTimestamp {
        let mut guard = self.last_hlc.lock().expect("hlc mutex poisoned");
        let next = HlcTimestamp::tick(guard.as_ref(), now_ms, self.device.device_id.clone());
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
            .map_err(|err| DomainError::Storage(format!("failed to serialize item: {err}")))?;
        self.outbox.enqueue(
            OutboxEntityKind::ClipboardItem,
            &item.id.to_string(),
            operation,
            &payload_json,
            hlc,
            now,
        )
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;
    use std::sync::{Arc, Mutex};

    use chrono::{DateTime, Utc};
    use pasting_domain::ports::{
        BlobStore, Clock, HistoryFilter, ItemRepository, OutboxRepository,
    };
    use pasting_domain::{
        BlobId, ClipKind, ClipboardItem, ContentHash, DeviceId, DomainResult, FileEntry,
        HlcTimestamp, ItemId, OutboxEntityKind, OutboxEntry, OutboxOperation, PrivacyPolicy,
        RawClipboardCapture, SyncCursor,
    };

    use super::*;

    #[derive(Default)]
    struct MemRepo {
        items: Mutex<HashMap<ItemId, ClipboardItem>>,
        blobs: Mutex<HashMap<BlobId, Vec<u8>>>,
        outbox: Mutex<Vec<OutboxEntry>>,
    }

    impl ItemRepository for MemRepo {
        fn save(&self, item: &ClipboardItem) -> DomainResult<()> {
            self.items.lock().unwrap().insert(item.id, item.clone());
            Ok(())
        }
        fn find_by_id(&self, id: ItemId) -> DomainResult<Option<ClipboardItem>> {
            Ok(self.items.lock().unwrap().get(&id).cloned())
        }
        fn find_active_by_hash(&self, hash: &ContentHash) -> DomainResult<Option<ClipboardItem>> {
            Ok(self
                .items
                .lock()
                .unwrap()
                .values()
                .find(|i| !i.is_deleted() && &i.content_hash == hash)
                .cloned())
        }
        fn search(&self, _filter: &HistoryFilter) -> DomainResult<Vec<ClipboardItem>> {
            Ok(self.items.lock().unwrap().values().cloned().collect())
        }
        fn prune_unpinned_older_than(&self, _max_items: usize) -> DomainResult<usize> {
            Ok(0)
        }
    }

    impl BlobStore for MemRepo {
        fn put(&self, bytes: &[u8]) -> DomainResult<BlobId> {
            let id = BlobId::from_bytes(bytes);
            self.blobs.lock().unwrap().insert(id.clone(), bytes.to_vec());
            Ok(id)
        }
        fn get(&self, id: &BlobId) -> DomainResult<Option<Vec<u8>>> {
            Ok(self.blobs.lock().unwrap().get(id).cloned())
        }
        fn exists(&self, id: &BlobId) -> DomainResult<bool> {
            Ok(self.blobs.lock().unwrap().contains_key(id))
        }
        fn delete(&self, id: &BlobId) -> DomainResult<()> {
            self.blobs.lock().unwrap().remove(id);
            Ok(())
        }
    }

    impl OutboxRepository for MemRepo {
        fn enqueue(
            &self,
            entity_kind: OutboxEntityKind,
            entity_id: &str,
            operation: OutboxOperation,
            payload_json: &str,
            hlc: &HlcTimestamp,
            now: DateTime<Utc>,
        ) -> DomainResult<()> {
            let mut ob = self.outbox.lock().unwrap();
            let id = i64::try_from(ob.len()).unwrap_or(0) + 1;
            ob.push(OutboxEntry {
                id,
                entity_kind,
                entity_id: entity_id.to_string(),
                operation,
                payload_json: payload_json.to_string(),
                hlc: hlc.clone(),
                created_at: now,
            });
            Ok(())
        }
        fn pending(&self, limit: usize) -> DomainResult<Vec<OutboxEntry>> {
            Ok(self.outbox.lock().unwrap().iter().take(limit).cloned().collect())
        }
        fn mark_acked(&self, _ids: &[i64]) -> DomainResult<()> {
            Ok(())
        }
        fn get_sync_cursor(&self) -> DomainResult<SyncCursor> {
            Ok(SyncCursor(0))
        }
        fn set_sync_cursor(&self, _cursor: SyncCursor) -> DomainResult<()> {
            Ok(())
        }
    }

    struct StaticClock;
    impl Clock for StaticClock {
        fn now(&self) -> DateTime<Utc> {
            Utc::now()
        }
    }

    #[test]
    fn enforces_priority_and_size_caps() {
        let mem = Arc::new(MemRepo::default());
        let policy = PrivacyPolicy {
            max_text_bytes: 32,
            max_image_bytes: 8,
            ..PrivacyPolicy::default()
        };

        let uc = CaptureClipUseCase::new(
            mem.clone(),
            mem.clone(),
            mem.clone(),
            Arc::new(StaticClock),
            DeviceContext {
                device_id: DeviceId::new("dev-1").unwrap(),
                device_name: "Mac".into(),
            },
            policy,
        );

        // Oversized text ignored
        let oversized = uc
            .execute(RawClipboardCapture {
                plain_text: Some("x".repeat(64)),
                rich_bytes: None,
                image_png: None,
                files: vec![],
                source_app: None,
                pasteboard_markers: vec![],
            })
            .unwrap();
        assert_eq!(oversized, CaptureOutcome::Ignored);

        // Oversized image ignored
        let oversized_img = uc
            .execute(RawClipboardCapture {
                plain_text: None,
                rich_bytes: None,
                image_png: Some((vec![0u8; 16], 10, 10)),
                files: vec![],
                source_app: None,
                pasteboard_markers: vec![],
            })
            .unwrap();
        assert_eq!(oversized_img, CaptureOutcome::Ignored);

        // Files take precedence over plain text
        let files_outcome = uc
            .execute(RawClipboardCapture {
                plain_text: Some("fallback".into()),
                rich_bytes: None,
                image_png: None,
                files: vec![FileEntry {
                    name: "spec.pdf".into(),
                    path: "/tmp/spec.pdf".into(),
                    size_bytes: Some(1024),
                    mime_type: None,
                }],
                source_app: None,
                pasteboard_markers: vec![],
            })
            .unwrap();
        assert!(matches!(files_outcome, CaptureOutcome::Captured(i) if i.kind() == ClipKind::Files));

        // Color copied from an editor/browser that also attaches HTML still classifies as Color
        let html_color_outcome = uc
            .execute(RawClipboardCapture {
                plain_text: Some("#8CF053".into()),
                rich_bytes: Some(("html".into(), b"<span>#8CF053</span>".to_vec())),
                image_png: None,
                files: vec![],
                source_app: None,
                pasteboard_markers: vec![],
            })
            .unwrap();
        assert!(
            matches!(html_color_outcome, CaptureOutcome::Captured(i) if i.kind() == ClipKind::Color)
        );
    }
}
