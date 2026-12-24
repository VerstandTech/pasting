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

        // Priority 3: Rich text (HTML / RTF) with plain fallback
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

        // Priority 4: Plain text (classified into Color / Link / Code / PlainText)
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
