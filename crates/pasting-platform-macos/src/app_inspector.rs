use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use pasting_domain::ports::{AppInspector, BlobStore};
use pasting_domain::{DomainResult, SourceApp};

use crate::color::process_app_icon_bytes;

/// Inspects the macOS frontmost application via `NSWorkspace`, extracts & caches its
/// 64×64 PNG icon in `BlobStore`, and computes a dominant brand accent color.
pub struct MacOsAppInspector {
    blobs: Arc<dyn BlobStore>,
    cache: Mutex<HashMap<String, SourceApp>>,
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    self_bundle_id: Option<String>,
}

impl MacOsAppInspector {
    pub fn new(blobs: Arc<dyn BlobStore>, self_bundle_id: Option<String>) -> Self {
        Self {
            blobs,
            cache: Mutex::new(HashMap::new()),
            self_bundle_id,
        }
    }

    #[cfg(target_os = "macos")]
    fn inspect_frontmost_raw(&self) -> Option<(String, String, Option<Vec<u8>>)> {
        use objc2::runtime::AnyObject;
        use objc2_app_kit::{NSBitmapImageFileType, NSBitmapImageRep, NSWorkspace};
        use objc2_foundation::NSDictionary;

        let workspace = NSWorkspace::sharedWorkspace();
        let app = workspace.frontmostApplication()?;

        let bundle_id = app
            .bundleIdentifier()
            .map_or_else(|| "unknown.app".to_string(), |s| s.to_string());

        if self
            .self_bundle_id
            .as_deref()
            .is_some_and(|me| me == bundle_id)
        {
            return None;
        }

        let display_name = app
            .localizedName()
            .map_or_else(|| bundle_id.clone(), |s| s.to_string());

        // Convert macOS NSImage directly to PNG via AppKit's native NSBitmapImageRep so
        // multi-page ICNS/TIFF icons decode reliably for every app (Chrome, Antigravity, Figma, etc.).
        let png_bytes = app
            .icon()
            .and_then(|icon| icon.TIFFRepresentation())
            .and_then(|tiff| {
                let rep = NSBitmapImageRep::imageRepWithData(&tiff)?;
                let props: objc2::rc::Retained<
                    NSDictionary<objc2_app_kit::NSBitmapImageRepPropertyKey, AnyObject>,
                > = NSDictionary::new();
                unsafe {
                    rep.representationUsingType_properties(NSBitmapImageFileType::PNG, &props)
                }
            })
            .map(|data| data.to_vec());

        Some((bundle_id, display_name, png_bytes))
    }

    #[cfg(not(target_os = "macos"))]
    #[allow(clippy::unused_self)]
    fn inspect_frontmost_raw(&self) -> Option<(String, String, Option<Vec<u8>>)> {
        None
    }
}

impl AppInspector for MacOsAppInspector {
    fn frontmost_app(&self) -> DomainResult<Option<SourceApp>> {
        let Some((bundle_id, display_name, tiff_bytes)) = self.inspect_frontmost_raw() else {
            return Ok(None);
        };

        if let Some(cached) = self.cache.lock().expect("app cache poisoned").get(&bundle_id) {
            return Ok(Some(cached.clone()));
        }

        let (icon_blob_id, accent_hex) = if let Some(raw) = tiff_bytes {
            match process_app_icon_bytes(&raw) {
                Ok((png_bytes, accent)) => {
                    let blob_id = self.blobs.put(&png_bytes)?;
                    (Some(blob_id), accent)
                }
                Err(err) => {
                    tracing::warn!(%bundle_id, "failed to process app icon: {err}");
                    (None, None)
                }
            }
        } else {
            (None, None)
        };

        let source = SourceApp {
            bundle_id: bundle_id.clone(),
            display_name,
            icon_blob_id,
            accent_hex,
        };

        self.cache
            .lock()
            .expect("app cache poisoned")
            .insert(bundle_id, source.clone());

        Ok(Some(source))
    }
}
