use std::collections::BTreeSet;

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use crate::error::{DomainError, DomainResult};
use crate::value_objects::{
    BlobId, CollectionId, ColorRgba, ContentHash, DeviceId, HlcTimestamp, ItemId,
};

/// High-level discriminant for fast filtering and UI badges.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ClipKind {
    PlainText,
    RichText,
    Link,
    Code,
    Color,
    Image,
    Files,
}

impl ClipKind {
    pub const fn label(self) -> &'static str {
        match self {
            Self::PlainText => "Text",
            Self::RichText => "Rich Text",
            Self::Link => "Link",
            Self::Code => "Code",
            Self::Color => "Color",
            Self::Image => "Image",
            Self::Files => "Files",
        }
    }
}

/// File reference copied from Finder / file manager.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileEntry {
    pub name: String,
    pub path: String,
    pub size_bytes: Option<u64>,
    pub mime_type: Option<String>,
}

/// Typed clipboard payload supporting rich previews in the Split Spotlight Popover.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ClipPayload {
    PlainText {
        text: String,
        char_count: usize,
        line_count: usize,
    },
    RichText {
        plain_text: String,
        rich_blob_id: BlobId,
        format: String,
    },
    Link {
        url: String,
        title: Option<String>,
        description: Option<String>,
        favicon_blob_id: Option<BlobId>,
        og_image_blob_id: Option<BlobId>,
    },
    Code {
        text: String,
        language: Option<String>,
        char_count: usize,
        line_count: usize,
    },
    Color {
        raw: String,
        rgba: ColorRgba,
    },
    Image {
        blob_id: BlobId,
        thumb_blob_id: Option<BlobId>,
        width: u32,
        height: u32,
        mime_type: String,
        size_bytes: u64,
    },
    Files {
        entries: Vec<FileEntry>,
    },
}

impl ClipPayload {
    pub const fn kind(&self) -> ClipKind {
        match self {
            Self::PlainText { .. } => ClipKind::PlainText,
            Self::RichText { .. } => ClipKind::RichText,
            Self::Link { .. } => ClipKind::Link,
            Self::Code { .. } => ClipKind::Code,
            Self::Color { .. } => ClipKind::Color,
            Self::Image { .. } => ClipKind::Image,
            Self::Files { .. } => ClipKind::Files,
        }
    }

    /// Plain text representation suitable for FTS5 indexing and `Shift+Enter` plain paste.
    pub fn searchable_text(&self) -> String {
        match self {
            Self::PlainText { text, .. } | Self::Code { text, .. } => text.clone(),
            Self::RichText { plain_text, .. } => plain_text.clone(),
            Self::Link {
                url,
                title,
                description,
                ..
            } => {
                let mut parts = vec![url.as_str()];
                if let Some(t) = title.as_deref() {
                    parts.push(t);
                }
                if let Some(d) = description.as_deref() {
                    parts.push(d);
                }
                parts.join(" ")
            }
            Self::Color { raw, rgba } => format!("{raw} {}", rgba.to_hex()),
            Self::Image {
                width,
                height,
                mime_type,
                ..
            } => format!("Image {width}x{height} {mime_type}"),
            Self::Files { entries } => entries
                .iter()
                .map(|entry| format!("{} {}", entry.name, entry.path))
                .collect::<Vec<_>>()
                .join("\n"),
        }
    }

    /// Single-line summary title shown in the right-hand history rail.
    pub fn preview_title(&self) -> String {
        match self {
            Self::PlainText { text, .. } | Self::Code { text, .. } => first_non_empty_line(text),
            Self::RichText { plain_text, .. } => first_non_empty_line(plain_text),
            Self::Link { url, title, .. } => title
                .as_deref()
                .filter(|s| !s.trim().is_empty())
                .map_or_else(|| strip_url_scheme(url), str::to_owned),
            Self::Color { raw, rgba } => format!("{} · {}", rgba.to_hex(), raw.trim()),
            Self::Image {
                width,
                height,
                mime_type,
                ..
            } => format!("Image · {width}×{height} ({mime_type})"),
            Self::Files { entries } => match entries.as_slice() {
                [] => "Empty file list".into(),
                [single] => single.name.clone(),
                [first, rest @ ..] => format!("{} (+{} more)", first.name, rest.len()),
            },
        }
    }

    /// Returns all blob IDs referenced by this payload (for Cloudflare R2 sync & GC).
    pub fn referenced_blobs(&self) -> Vec<BlobId> {
        let mut blobs = Vec::new();
        match self {
            Self::RichText { rich_blob_id, .. } => blobs.push(rich_blob_id.clone()),
            Self::Link {
                favicon_blob_id,
                og_image_blob_id,
                ..
            } => {
                if let Some(id) = favicon_blob_id {
                    blobs.push(id.clone());
                }
                if let Some(id) = og_image_blob_id {
                    blobs.push(id.clone());
                }
            }
            Self::Image {
                blob_id,
                thumb_blob_id,
                ..
            } => {
                blobs.push(blob_id.clone());
                if let Some(id) = thumb_blob_id {
                    blobs.push(id.clone());
                }
            }
            Self::PlainText { .. }
            | Self::Code { .. }
            | Self::Color { .. }
            | Self::Files { .. } => {}
        }
        blobs
    }
}

fn first_non_empty_line(text: &str) -> String {
    text.lines()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .unwrap_or("(empty)")
        .chars()
        .take(120)
        .collect()
}

fn strip_url_scheme(url: &str) -> String {
    url.strip_prefix("https://")
        .or_else(|| url.strip_prefix("http://"))
        .unwrap_or(url)
        .to_string()
}

/// Metadata identifying the application from which the item was copied.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SourceApp {
    pub bundle_id: String,
    pub display_name: String,
    pub icon_blob_id: Option<BlobId>,
    pub accent_hex: Option<String>,
}

/// Aggregate root representing one captured clipboard entry.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClipboardItem {
    pub id: ItemId,
    pub content_hash: ContentHash,
    pub payload: ClipPayload,
    pub source_app: Option<SourceApp>,
    pub origin_device_id: DeviceId,
    pub origin_device_name: String,
    pub collection_ids: BTreeSet<CollectionId>,
    pub is_pinned: bool,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
    pub hlc: HlcTimestamp,
    pub deleted_at: Option<DateTime<Utc>>,
}

impl ClipboardItem {
    #[allow(clippy::too_many_arguments)]
    pub fn capture(
        content_hash: ContentHash,
        payload: ClipPayload,
        source_app: Option<SourceApp>,
        origin_device_id: DeviceId,
        origin_device_name: impl Into<String>,
        now: DateTime<Utc>,
        hlc: HlcTimestamp,
    ) -> Self {
        Self {
            id: ItemId::new(),
            content_hash,
            payload,
            source_app,
            origin_device_id,
            origin_device_name: origin_device_name.into(),
            collection_ids: BTreeSet::new(),
            is_pinned: false,
            created_at: now,
            updated_at: now,
            hlc,
            deleted_at: None,
        }
    }

    pub const fn is_deleted(&self) -> bool {
        self.deleted_at.is_some()
    }

    pub const fn kind(&self) -> ClipKind {
        self.payload.kind()
    }

    /// Re-promotes an existing item to the top of history (on deduplicated copy or paste).
    pub fn bump_recency(&mut self, now: DateTime<Utc>, hlc: HlcTimestamp) {
        self.updated_at = now;
        self.deleted_at = None;
        self.hlc = hlc;
    }

    pub fn set_pinned(&mut self, pinned: bool, now: DateTime<Utc>, hlc: HlcTimestamp) {
        self.is_pinned = pinned;
        self.updated_at = now;
        self.hlc = hlc;
    }

    pub fn assign_collection(
        &mut self,
        collection_id: CollectionId,
        now: DateTime<Utc>,
        hlc: HlcTimestamp,
    ) -> bool {
        if self.collection_ids.insert(collection_id) {
            self.updated_at = now;
            self.hlc = hlc;
            true
        } else {
            false
        }
    }

    pub fn remove_collection(
        &mut self,
        collection_id: CollectionId,
        now: DateTime<Utc>,
        hlc: HlcTimestamp,
    ) -> bool {
        if self.collection_ids.remove(&collection_id) {
            self.updated_at = now;
            self.hlc = hlc;
            true
        } else {
            false
        }
    }

    /// Marks the item as tombstoned so deletion propagates reliably to all synced devices.
    pub fn soft_delete(&mut self, now: DateTime<Utc>, hlc: HlcTimestamp) {
        self.deleted_at = Some(now);
        self.updated_at = now;
        self.hlc = hlc;
    }

    /// Deterministic LWW merge using Hybrid Logical Clock ordering.
    /// Returns `true` if `remote` won and replaced local state.
    pub fn merge_remote(&mut self, remote: Self) -> bool {
        if remote.hlc > self.hlc {
            *self = remote;
            true
        } else {
            false
        }
    }

    pub fn referenced_blobs(&self) -> Vec<BlobId> {
        let mut blobs = self.payload.referenced_blobs();
        if let Some(icon) = self.source_app.as_ref().and_then(|app| app.icon_blob_id.as_ref()) {
            blobs.push(icon.clone());
        }
        blobs
    }
}

/// User-defined collection / pinboard tab (e.g., "Useful Links", "Commands").
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Collection {
    pub id: CollectionId,
    pub name: String,
    pub color_hex: String,
    pub sort_order: i32,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
    pub hlc: HlcTimestamp,
    pub deleted_at: Option<DateTime<Utc>>,
}

impl Collection {
    pub fn new(
        name: impl Into<String>,
        color_hex: impl Into<String>,
        sort_order: i32,
        now: DateTime<Utc>,
        hlc: HlcTimestamp,
    ) -> DomainResult<Self> {
        let trimmed = name.into().trim().to_string();
        if trimmed.is_empty() || trimmed.len() > 64 {
            return Err(DomainError::Validation(
                "Collection name must be 1..=64 characters".into(),
            ));
        }
        Ok(Self {
            id: CollectionId::new(),
            name: trimmed,
            color_hex: color_hex.into(),
            sort_order,
            created_at: now,
            updated_at: now,
            hlc,
            deleted_at: None,
        })
    }

    pub fn rename(&mut self, name: impl Into<String>, now: DateTime<Utc>, hlc: HlcTimestamp) -> DomainResult<()> {
        let trimmed = name.into().trim().to_string();
        if trimmed.is_empty() || trimmed.len() > 64 {
            return Err(DomainError::Validation(
                "Collection name must be 1..=64 characters".into(),
            ));
        }
        self.name = trimmed;
        self.updated_at = now;
        self.hlc = hlc;
        Ok(())
    }

    pub fn soft_delete(&mut self, now: DateTime<Utc>, hlc: HlcTimestamp) {
        self.deleted_at = Some(now);
        self.updated_at = now;
        self.hlc = hlc;
    }
}

/// Raw capture emitted by an OS clipboard observer before classification and persistence.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RawClipboardCapture {
    pub plain_text: Option<String>,
    pub rich_bytes: Option<(String, Vec<u8>)>,
    pub image_png: Option<(Vec<u8>, u32, u32)>,
    pub files: Vec<FileEntry>,
    pub source_app: Option<SourceApp>,
    pub pasteboard_markers: Vec<String>,
}

/// Privacy rules preventing passwords and transient secrets from entering history or sync.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PrivacyPolicy {
    pub ignored_bundle_ids: BTreeSet<String>,
    pub ignored_pasteboard_markers: BTreeSet<String>,
    pub max_text_bytes: usize,
    pub max_image_bytes: usize,
}

impl Default for PrivacyPolicy {
    fn default() -> Self {
        let ignored_bundle_ids = [
            "com.1password.1password",
            "com.agilebits.onepassword7",
            "com.bitwarden.desktop",
            "com.apple.keychainaccess",
            "org.keepassxc.keepassxc",
        ]
        .into_iter()
        .map(str::to_owned)
        .collect();

        let ignored_pasteboard_markers = [
            "org.nspasteboard.ConcealedType",
            "org.nspasteboard.TransientType",
            "org.nspasteboard.AutoGeneratedType",
            "com.agilebits.onepassword",
        ]
        .into_iter()
        .map(str::to_owned)
        .collect();

        Self {
            ignored_bundle_ids,
            ignored_pasteboard_markers,
            max_text_bytes: 2 * 1024 * 1024,
            max_image_bytes: 25 * 1024 * 1024,
        }
    }
}

impl PrivacyPolicy {
    pub fn should_ignore(&self, capture: &RawClipboardCapture) -> bool {
        if capture
            .pasteboard_markers
            .iter()
            .any(|marker| self.ignored_pasteboard_markers.contains(marker))
        {
            return true;
        }
        if let Some(app) = capture.source_app.as_ref()
            && self.ignored_bundle_ids.contains(&app.bundle_id)
        {
            return true;
        }
        false
    }
}

/// Persistent sync cursor tracking the highest server sequence applied locally.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct SyncCursor(pub u64);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OutboxEntityKind {
    ClipboardItem,
    Collection,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OutboxOperation {
    Upsert,
    Delete,
}

/// Pending local mutation queued for E2EE delta upload.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OutboxEntry {
    pub id: i64,
    pub entity_kind: OutboxEntityKind,
    pub entity_id: String,
    pub operation: OutboxOperation,
    pub payload_json: String,
    pub hlc: HlcTimestamp,
    pub created_at: DateTime<Utc>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn privacy_policy_blocks_concealed_and_password_manager_copies() {
        let policy = PrivacyPolicy::default();

        let concealed = RawClipboardCapture {
            plain_text: Some("super-secret-password".into()),
            rich_bytes: None,
            image_png: None,
            files: vec![],
            source_app: None,
            pasteboard_markers: vec!["org.nspasteboard.ConcealedType".into()],
        };
        assert!(policy.should_ignore(&concealed));

        let from_1password = RawClipboardCapture {
            plain_text: Some("token".into()),
            rich_bytes: None,
            image_png: None,
            files: vec![],
            source_app: Some(SourceApp {
                bundle_id: "com.1password.1password".into(),
                display_name: "1Password".into(),
                icon_blob_id: None,
                accent_hex: None,
            }),
            pasteboard_markers: vec![],
        };
        assert!(policy.should_ignore(&from_1password));
    }

    #[test]
    fn merge_remote_uses_hlc_total_order() {
        let dev_a = DeviceId::new("macbook").unwrap();
        let dev_b = DeviceId::new("iphone").unwrap();
        let now = Utc::now();

        let mut local = ClipboardItem::capture(
            ContentHash::from_bytes(b"hello"),
            ClipPayload::PlainText {
                text: "hello".into(),
                char_count: 5,
                line_count: 1,
            },
            None,
            dev_a.clone(),
            "MacBook Pro",
            now,
            HlcTimestamp::new(1_000, 0, dev_a),
        );

        let mut remote = local.clone();
        remote.set_pinned(true, now, HlcTimestamp::new(1_005, 0, dev_b));

        assert!(local.merge_remote(remote));
        assert!(local.is_pinned);
    }

    #[test]
    fn payload_previews_referenced_blobs_and_collection_validation() {
        let img_blob = BlobId::from_bytes(b"png-bytes");
        let icon_blob = BlobId::from_bytes(b"icon-bytes");
        let dev = DeviceId::new("mac").unwrap();
        let now = Utc::now();
        let hlc = HlcTimestamp::new(1_000, 0, dev.clone());

        let mut item = ClipboardItem::capture(
            ContentHash::from_bytes(b"png-bytes"),
            ClipPayload::Image {
                blob_id: img_blob.clone(),
                thumb_blob_id: None,
                width: 800,
                height: 600,
                mime_type: "image/png".into(),
                size_bytes: 12_345,
            },
            Some(SourceApp {
                bundle_id: "com.figma.Desktop".into(),
                display_name: "Figma".into(),
                icon_blob_id: Some(icon_blob.clone()),
                accent_hex: Some("#A259FF".into()),
            }),
            dev.clone(),
            "Mac",
            now,
            hlc.clone(),
        );

        assert!(item.payload.preview_title().contains("800×600"));
        assert_eq!(item.referenced_blobs(), vec![img_blob, icon_blob]);

        assert!(Collection::new("   ", "#fff", 0, now, hlc.clone()).is_err());
        let mut col = Collection::new("Useful Links", "#3B82F6", 0, now, hlc.clone()).unwrap();
        assert!(col.rename("Design Refs", now, hlc.clone()).is_ok());
        assert!(col.rename("", now, hlc.clone()).is_err());

        assert!(item.assign_collection(col.id, now, hlc.clone()));
        assert!(!item.assign_collection(col.id, now, hlc.clone()));
        assert!(item.remove_collection(col.id, now, hlc.clone()));

        item.soft_delete(now, HlcTimestamp::new(2_000, 0, dev.clone()));
        assert!(item.is_deleted());
        col.soft_delete(now, HlcTimestamp::new(2_001, 0, dev));
        assert!(col.deleted_at.is_some());
    }
}
