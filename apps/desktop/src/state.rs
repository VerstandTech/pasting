use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use chrono::{DateTime, Utc};
use gpui::{Hsla, Image, ImageFormat, Rgba, rgba};
use pasting_application::{
    CaptureClipUseCase, CaptureOutcome, DeviceContext, ManageItemsUseCase, PasteItemUseCase,
    PasteMode, SearchHistoryUseCase,
};
use pasting_domain::ports::{BlobStore, ClipboardSource, HistoryFilter, SystemClock};
use pasting_domain::{
    BlobId, ClipKind, ClipboardItem, DeviceId, DomainError, DomainResult, ItemId, PrivacyPolicy,
};
use pasting_infra_local::{FsBlobStore, SqliteStore, UpdateState, fetch_link_preview};
use pasting_platform_macos::{MacOsAppInspector, MacOsClipboard};

/// Top-level dependency injection container wiring domain ports to local SQLite, FS blobs,
/// and macOS native adapters.
pub struct AppServices {
    pub blobs: Arc<FsBlobStore>,
    pub clipboard: Option<Arc<MacOsClipboard>>,
    pub capture: CaptureClipUseCase,
    pub search: SearchHistoryUseCase,
    pub paste: PasteItemUseCase,
    pub manage: ManageItemsUseCase,
    pub update_state: Arc<Mutex<UpdateState>>,
    accessibility_banner_dismissed: AtomicBool,
    quick_look_open: AtomicBool,
    image_cache: Mutex<HashMap<BlobId, Arc<Image>>>,
    file_image_cache: Mutex<HashMap<PathBuf, Arc<Image>>>,
    enrichment_attempted: Mutex<HashSet<ItemId>>,
}

impl AppServices {
    pub fn initialize() -> DomainResult<Arc<Self>> {
        let data_dir = resolve_data_dir()?;
        std::fs::create_dir_all(&data_dir)
            .map_err(|err| DomainError::Storage(format!("create data dir: {err}")))?;

        let db_path = data_dir.join("pasting.sqlite");
        let blobs_dir = data_dir.join("blobs");

        let store = Arc::new(SqliteStore::open(&db_path)?);
        let blobs = Arc::new(FsBlobStore::open(&blobs_dir)?);
        let clock = Arc::new(SystemClock);

        let device_name = current_device_name();
        let device_id = load_or_create_device_id(&data_dir);

        let inspector = Arc::new(MacOsAppInspector::new(
            blobs.clone(),
            Some("com.verstand.pasting".to_string()),
        ));
        let clipboard = Arc::new(MacOsClipboard::new(inspector));

        let capture = CaptureClipUseCase::new(
            store.clone(),
            blobs.clone(),
            store.clone(),
            clock.clone(),
            DeviceContext {
                device_id: device_id.clone(),
                device_name,
            },
            PrivacyPolicy::default(),
        );

        let search = SearchHistoryUseCase::new(store.clone());
        let paste = PasteItemUseCase::new(
            store.clone(),
            blobs.clone(),
            clipboard.clone(),
            clock.clone(),
            device_id.clone(),
        );
        let manage = ManageItemsUseCase::new(store.clone(), store.clone(), store, clock, device_id);

        Ok(Arc::new(Self {
            blobs,
            clipboard: Some(clipboard),
            capture,
            search,
            paste,
            manage,
            update_state: Arc::new(Mutex::new(UpdateState::Idle)),
            accessibility_banner_dismissed: AtomicBool::new(false),
            quick_look_open: AtomicBool::new(false),
            image_cache: Mutex::new(HashMap::new()),
            file_image_cache: Mutex::new(HashMap::new()),
            enrichment_attempted: Mutex::new(HashSet::new()),
        }))
    }

    #[cfg(test)]
    pub fn for_testing(
        blobs_dir: &std::path::Path,
        clipboard: Arc<dyn ClipboardSource>,
    ) -> DomainResult<Arc<Self>> {
        let store = Arc::new(SqliteStore::open_in_memory()?);
        let blobs = Arc::new(FsBlobStore::open(blobs_dir)?);
        let clock = Arc::new(SystemClock);
        let device_id = DeviceId::new("test-mac").expect("valid test device id");

        let capture = CaptureClipUseCase::new(
            store.clone(),
            blobs.clone(),
            store.clone(),
            clock.clone(),
            DeviceContext {
                device_id: device_id.clone(),
                device_name: "Test MacBook".into(),
            },
            PrivacyPolicy::default(),
        );
        let search = SearchHistoryUseCase::new(store.clone());
        let paste = PasteItemUseCase::new(
            store.clone(),
            blobs.clone(),
            clipboard,
            clock.clone(),
            device_id.clone(),
        );
        let manage = ManageItemsUseCase::new(store.clone(), store.clone(), store, clock, device_id);

        Ok(Arc::new(Self {
            blobs,
            clipboard: None,
            capture,
            search,
            paste,
            manage,
            update_state: Arc::new(Mutex::new(UpdateState::Idle)),
            accessibility_banner_dismissed: AtomicBool::new(false),
            quick_look_open: AtomicBool::new(false),
            image_cache: Mutex::new(HashMap::new()),
            file_image_cache: Mutex::new(HashMap::new()),
            enrichment_attempted: Mutex::new(HashSet::new()),
        }))
    }

    pub fn current_update_state(&self) -> UpdateState {
        self.update_state
            .lock()
            .expect("update_state mutex poisoned")
            .clone()
    }

    pub fn set_update_state(&self, state: UpdateState) {
        *self
            .update_state
            .lock()
            .expect("update_state mutex poisoned") = state;
    }

    pub fn is_accessibility_banner_dismissed(&self) -> bool {
        self.accessibility_banner_dismissed.load(Ordering::SeqCst)
    }

    pub fn dismiss_accessibility_banner(&self) {
        self.accessibility_banner_dismissed
            .store(true, Ordering::SeqCst);
    }

    pub fn is_quick_look_open(&self) -> bool {
        self.quick_look_open.load(Ordering::SeqCst)
    }

    pub fn set_quick_look_open(&self, open: bool) {
        self.quick_look_open.store(open, Ordering::SeqCst);
    }

    pub fn capture_current_clipboard(&self) -> DomainResult<CaptureOutcome> {
        let Some(clipboard) = self.clipboard.as_ref() else {
            return Ok(CaptureOutcome::Ignored);
        };
        let Some(raw) = ClipboardSource::read_snapshot(&**clipboard)? else {
            return Ok(CaptureOutcome::Ignored);
        };
        self.capture.execute(raw)
    }

    pub fn query_history(
        &self,
        query: &str,
        tab: FilterTab,
    ) -> DomainResult<Vec<ClipboardItem>> {
        let trimmed = query.trim();
        let filter = HistoryFilter {
            query: (!trimmed.is_empty()).then(|| trimmed.to_string()),
            collection_id: None,
            kind: tab.clip_kind(),
            pinned_only: matches!(tab, FilterTab::Pinned),
            limit: 80,
            offset: 0,
        };
        self.search.execute(&filter)
    }

    pub fn paste_item(&self, item_id: ItemId, mode: PasteMode) -> DomainResult<ClipboardItem> {
        self.paste.execute(item_id, mode)
    }

    pub fn copy_plain_text(&self, text: &str) -> DomainResult<()> {
        if let Some(clipboard) = self.clipboard.as_ref() {
            clipboard.write_plain_text(text)?;
        }
        Ok(())
    }

    pub fn toggle_pin(&self, item_id: ItemId, currently_pinned: bool) -> DomainResult<ClipboardItem> {
        self.manage.set_pinned(item_id, !currently_pinned)
    }

    pub fn delete_item(&self, item_id: ItemId) -> DomainResult<()> {
        self.manage.delete_item(item_id)
    }

    /// Marks `item_id` as queued for `OpenGraph` enrichment once per app session.
    pub fn claim_link_enrichment(&self, item_id: ItemId) -> bool {
        self.enrichment_attempted
            .lock()
            .expect("enrichment set poisoned")
            .insert(item_id)
    }

    /// Fetches `OpenGraph` metadata + `og:image` + favicon for a copied URL and persists them locally.
    pub fn enrich_link(&self, item_id: ItemId, url: &str) -> DomainResult<bool> {
        let preview = fetch_link_preview(url)?;
        let favicon_blob_id = preview
            .favicon_png
            .as_deref()
            .map(|bytes| self.blobs.put(bytes))
            .transpose()?;
        let og_image_blob_id = preview
            .og_image_png
            .as_deref()
            .map(|bytes| self.blobs.put(bytes))
            .transpose()?;

        let has_data = preview.title.is_some()
            || preview.description.is_some()
            || favicon_blob_id.is_some()
            || og_image_blob_id.is_some();

        if !has_data {
            return Ok(false);
        }

        self.manage.enrich_link_metadata(
            item_id,
            preview.title,
            preview.description,
            favicon_blob_id,
            og_image_blob_id,
        )?;
        Ok(true)
    }

    /// Loads and caches a PNG blob as a GPUI `Image` for fast 120fps rendering.
    pub fn load_png_image(&self, blob_id: &BlobId) -> Option<Arc<Image>> {
        if let Some(cached) = self
            .image_cache
            .lock()
            .expect("image cache poisoned")
            .get(blob_id)
        {
            return Some(cached.clone());
        }

        let bytes = self.blobs.get(blob_id).ok().flatten()?;
        let image = Arc::new(Image::from_bytes(ImageFormat::Png, bytes));
        self.image_cache
            .lock()
            .expect("image cache poisoned")
            .insert(blob_id.clone(), image.clone());
        Some(image)
    }

    /// Loads and caches an image file from disk (PNG, JPEG, WebP, GIF, TIFF) as a GPUI `Image`.
    pub fn load_image_file(&self, path: &std::path::Path) -> Option<Arc<Image>> {
        if let Some(cached) = self
            .file_image_cache
            .lock()
            .expect("file image cache poisoned")
            .get(path)
        {
            return Some(cached.clone());
        }

        let ext = path.extension()?.to_str()?.to_ascii_lowercase();
        let format = match ext.as_str() {
            "png" => ImageFormat::Png,
            "jpg" | "jpeg" => ImageFormat::Jpeg,
            "webp" => ImageFormat::Webp,
            "gif" => ImageFormat::Gif,
            "tif" | "tiff" => ImageFormat::Tiff,
            "bmp" => ImageFormat::Bmp,
            _ => return None,
        };

        // Guard against accidentally reading huge multi-hundred-MB files into memory
        let meta = std::fs::metadata(path).ok()?;
        if meta.len() == 0 || meta.len() > 40 * 1024 * 1024 {
            return None;
        }
        let bytes = std::fs::read(path).ok()?;
        let image = Arc::new(Image::from_bytes(format, bytes));
        self.file_image_cache
            .lock()
            .expect("file image cache poisoned")
            .insert(path.to_path_buf(), image.clone());
        Some(image)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FilterTab {
    History,
    Pinned,
    Links,
    Code,
    Images,
}

impl FilterTab {
    pub const ALL: [Self; 5] = [
        Self::History,
        Self::Pinned,
        Self::Links,
        Self::Code,
        Self::Images,
    ];

    pub const fn label(self) -> &'static str {
        match self {
            Self::History => "All",
            Self::Pinned => "Pinned",
            Self::Links => "Links",
            Self::Code => "Code",
            Self::Images => "Images",
        }
    }

    pub const fn clip_kind(self) -> Option<ClipKind> {
        match self {
            Self::History | Self::Pinned => None,
            Self::Links => Some(ClipKind::Link),
            Self::Code => Some(ClipKind::Code),
            Self::Images => Some(ClipKind::Image),
        }
    }

    pub const fn next(self) -> Self {
        match self {
            Self::History => Self::Pinned,
            Self::Pinned => Self::Links,
            Self::Links => Self::Code,
            Self::Code => Self::Images,
            Self::Images => Self::History,
        }
    }
}

fn resolve_data_dir() -> DomainResult<PathBuf> {
    dirs::data_local_dir()
        .map(|base| base.join("Pasting"))
        .ok_or_else(|| DomainError::Storage("could not resolve local application data dir".into()))
}

fn load_or_create_device_id(data_dir: &std::path::Path) -> DeviceId {
    let path = data_dir.join("device_id");
    if let Ok(existing) = std::fs::read_to_string(&path)
        && let Ok(id) = DeviceId::new(existing)
    {
        return id;
    }
    let fresh = DeviceId::generate();
    let _ = std::fs::write(&path, fresh.as_str());
    fresh
}

fn current_device_name() -> String {
    std::env::var("HOSTNAME")
        .or_else(|_| std::env::var("USER").map(|u| format!("{u}'s Mac")))
        .unwrap_or_else(|_| "MacBook".to_string())
}

pub fn format_relative_short(dt: DateTime<Utc>) -> String {
    let secs = (Utc::now() - dt).num_seconds().max(0);
    if secs < 45 {
        "now".into()
    } else if secs < 3_600 {
        format!("{}m", secs / 60)
    } else if secs < 86_400 {
        format!("{}h", secs / 3_600)
    } else {
        format!("{}d", secs / 86_400)
    }
}

pub fn format_relative_long(dt: DateTime<Utc>) -> String {
    let secs = (Utc::now() - dt).num_seconds().max(0);
    if secs < 45 {
        "just now".into()
    } else if secs < 3_600 {
        let mins = secs / 60;
        if mins == 1 {
            "1 minute ago".into()
        } else {
            format!("{mins} minutes ago")
        }
    } else if secs < 86_400 {
        let hrs = secs / 3_600;
        if hrs == 1 {
            "1 hour ago".into()
        } else {
            format!("{hrs} hours ago")
        }
    } else {
        let days = secs / 86_400;
        if days == 1 {
            "yesterday".into()
        } else {
            format!("{days} days ago")
        }
    }
}

pub fn parse_hex_hsla(hex: &str, alpha: u8) -> Option<Hsla> {
    let clean = hex.trim().strip_prefix('#')?;
    if clean.len() != 6 {
        return None;
    }
    let r = u32::from_str_radix(&clean[0..2], 16).ok()?;
    let g = u32::from_str_radix(&clean[2..4], 16).ok()?;
    let b = u32::from_str_radix(&clean[4..6], 16).ok()?;
    let packed = (r << 24) | (g << 16) | (b << 8) | u32::from(alpha);
    let color: Rgba = rgba(packed);
    Some(color.into())
}

#[cfg(test)]
mod tests {
    use chrono::Duration;

    use super::*;

    #[test]
    fn filter_tab_cycles_and_maps_clip_kinds() {
        assert_eq!(FilterTab::History.next(), FilterTab::Pinned);
        assert_eq!(FilterTab::Images.next(), FilterTab::History);
        assert_eq!(FilterTab::Links.clip_kind(), Some(ClipKind::Link));
        assert_eq!(FilterTab::History.clip_kind(), None);
    }

    #[test]
    fn relative_time_and_hex_color_helpers_work_cleanly() {
        let now = Utc::now();
        assert_eq!(format_relative_short(now), "now");
        assert_eq!(format_relative_long(now), "just now");
        assert_eq!(format_relative_short(now - Duration::minutes(5)), "5m");
        assert_eq!(format_relative_long(now - Duration::hours(1)), "1 hour ago");
        assert_eq!(format_relative_long(now - Duration::days(1)), "yesterday");

        assert!(parse_hex_hsla("#6366F1", 0xFF).is_some());
        assert!(parse_hex_hsla("invalid", 0xFF).is_none());
    }
}
