use std::sync::Arc;
use std::sync::atomic::{AtomicIsize, Ordering};
#[cfg(target_os = "macos")]
use std::time::Duration;

use pasting_domain::ports::{AppInspector, ClipboardSource};
#[cfg(target_os = "macos")]
use pasting_domain::FileEntry;
use pasting_domain::{DomainError, DomainResult, RawClipboardCapture};

#[cfg(target_os = "macos")]
use crate::color::normalize_clipboard_image;

/// macOS `NSPasteboard` + `CGEvent` auto-paste adapter implementing `ClipboardSource`.
pub struct MacOsClipboard {
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    inspector: Arc<dyn AppInspector>,
    /// Tracks changeCount values written by Pasting itself so the watcher ignores self-writes.
    last_self_change_count: AtomicIsize,
}

impl MacOsClipboard {
    pub fn new(inspector: Arc<dyn AppInspector>) -> Self {
        Self {
            inspector,
            last_self_change_count: AtomicIsize::new(-1),
        }
    }

    /// Returns the current `NSPasteboard.changeCount`. Very cheap (~0% CPU) for 150ms polling.
    #[cfg(target_os = "macos")]
    pub fn change_count(&self) -> isize {
        use objc2_app_kit::NSPasteboard;
        NSPasteboard::generalPasteboard().changeCount()
    }

    #[cfg(not(target_os = "macos"))]
    pub fn change_count(&self) -> isize {
        0
    }

    /// Returns `true` if `count` matches the most recent pasteboard write performed by Pasting.
    pub fn is_self_write(&self, count: isize) -> bool {
        self.last_self_change_count.load(Ordering::SeqCst) == count
    }

    #[cfg(target_os = "macos")]
    fn record_self_change_count(&self) {
        let count = self.change_count();
        self.last_self_change_count.store(count, Ordering::SeqCst);
    }
}

impl ClipboardSource for MacOsClipboard {
    #[cfg(target_os = "macos")]
    fn write_plain_text(&self, text: &str) -> DomainResult<()> {
        use objc2_app_kit::{NSPasteboard, NSPasteboardTypeString};
        use objc2_foundation::{NSArray, NSString};

        let pasteboard = NSPasteboard::generalPasteboard();
        pasteboard.clearContents();
        let types = NSArray::from_slice(&[unsafe { NSPasteboardTypeString }]);
        let _ = unsafe { pasteboard.declareTypes_owner(&types, None) };
        let ns_text = NSString::from_str(text);
        let ok = unsafe { pasteboard.setString_forType(&ns_text, NSPasteboardTypeString) };
        if !ok {
            return Err(DomainError::Platform(
                "NSPasteboard::setString_forType failed".into(),
            ));
        }
        self.record_self_change_count();
        Ok(())
    }

    #[cfg(not(target_os = "macos"))]
    fn write_plain_text(&self, _text: &str) -> DomainResult<()> {
        Err(DomainError::Platform("macOS only".into()))
    }

    #[cfg(target_os = "macos")]
    fn write_rich_bytes(
        &self,
        format: &str,
        rich: &[u8],
        plain_fallback: &str,
    ) -> DomainResult<()> {
        use objc2_app_kit::{
            NSPasteboard, NSPasteboardTypeHTML, NSPasteboardTypeRTF, NSPasteboardTypeString,
        };
        use objc2_foundation::{NSArray, NSData, NSString};

        let pasteboard = NSPasteboard::generalPasteboard();
        pasteboard.clearContents();

        let rich_type = match format {
            "html" => unsafe { NSPasteboardTypeHTML },
            _ => unsafe { NSPasteboardTypeRTF },
        };
        let types = NSArray::from_slice(&[rich_type, unsafe { NSPasteboardTypeString }]);
        let _ = unsafe { pasteboard.declareTypes_owner(&types, None) };

        let rich_data = NSData::with_bytes(rich);
        let _ = pasteboard.setData_forType(Some(&rich_data), rich_type);

        let ns_plain = NSString::from_str(plain_fallback);
        let _ = unsafe { pasteboard.setString_forType(&ns_plain, NSPasteboardTypeString) };

        self.record_self_change_count();
        Ok(())
    }

    #[cfg(not(target_os = "macos"))]
    fn write_rich_bytes(
        &self,
        _format: &str,
        _rich: &[u8],
        _plain_fallback: &str,
    ) -> DomainResult<()> {
        Err(DomainError::Platform("macOS only".into()))
    }

    #[cfg(target_os = "macos")]
    fn write_image_png(&self, png_bytes: &[u8]) -> DomainResult<()> {
        use objc2::AnyThread;
        use objc2_app_kit::{NSImage, NSPasteboard, NSPasteboardTypePNG, NSPasteboardTypeTIFF};
        use objc2_foundation::{NSArray, NSData};

        let pasteboard = NSPasteboard::generalPasteboard();
        pasteboard.clearContents();

        let png_data = NSData::with_bytes(png_bytes);
        let tiff_data = NSImage::initWithData(NSImage::alloc(), &png_data)
            .and_then(|img| img.TIFFRepresentation());

        if let Some(tiff) = tiff_data {
            let types = NSArray::from_slice(&[unsafe { NSPasteboardTypePNG }, unsafe {
                NSPasteboardTypeTIFF
            }]);
            let _ = unsafe { pasteboard.declareTypes_owner(&types, None) };
            let png_ok = unsafe { pasteboard.setData_forType(Some(&png_data), NSPasteboardTypePNG) };
            let tiff_ok = unsafe { pasteboard.setData_forType(Some(&tiff), NSPasteboardTypeTIFF) };
            if !png_ok && !tiff_ok {
                return Err(DomainError::Platform(
                    "NSPasteboard PNG/TIFF write failed".into(),
                ));
            }
        } else {
            let types = NSArray::from_slice(&[unsafe { NSPasteboardTypePNG }]);
            let _ = unsafe { pasteboard.declareTypes_owner(&types, None) };
            let ok = unsafe { pasteboard.setData_forType(Some(&png_data), NSPasteboardTypePNG) };
            if !ok {
                return Err(DomainError::Platform(
                    "NSPasteboard PNG write failed".into(),
                ));
            }
        }

        self.record_self_change_count();
        Ok(())
    }

    #[cfg(not(target_os = "macos"))]
    fn write_image_png(&self, _png_bytes: &[u8]) -> DomainResult<()> {
        Err(DomainError::Platform("macOS only".into()))
    }

    /// Synthesizes `Cmd+V` into the previously active application after allowing focus to return.
    ///
    /// Requires macOS Accessibility permission (`AXIsProcessTrusted`). Uses an isolated
    /// `PrivateState` event source (preventing held `Enter`/`Shift` bleed) and posts to
    /// `AnnotatedSessionEventTap` so modern macOS delivers `Cmd+V` reliably into browsers,
    /// Electron apps (Make/Integromat, Slack, Antigravity), and native apps alike.
    #[cfg(target_os = "macos")]
    fn trigger_paste(&self) -> DomainResult<()> {
        use objc2_core_graphics::{
            CGEvent, CGEventFlags, CGEventSource, CGEventSourceStateID, CGEventTapLocation,
        };

        // macOS virtual key code for ANSI 'V'
        const KVK_ANSI_V: u16 = 0x09;

        if !crate::accessibility::is_accessibility_trusted() {
            tracing::warn!(
                "macOS Accessibility permission not granted; item copied to clipboard but \
                 synthetic Cmd+V requires Accessibility in System Settings"
            );
            return Ok(());
        }

        std::thread::spawn(|| {
            // Allow macOS + Chromium/Electron/web apps (Chrome, Firefox, Make/Integromat, Slack)
            // enough time to finish regaining window & input-field focus after Pasting hides.
            std::thread::sleep(Duration::from_millis(180));

            let source = CGEventSource::new(CGEventSourceStateID::Private)
                .or_else(|| CGEventSource::new(CGEventSourceStateID::CombinedSessionState));
            let Some(source) = source else {
                tracing::warn!("CGEventSource::new returned None (Accessibility not granted?)");
                return;
            };

            let key_down = CGEvent::new_keyboard_event(Some(&source), KVK_ANSI_V, true);
            let key_up = CGEvent::new_keyboard_event(Some(&source), KVK_ANSI_V, false);

            if let (Some(down), Some(up)) = (key_down, key_up) {
                CGEvent::set_flags(Some(&down), CGEventFlags::MaskCommand);
                CGEvent::set_flags(Some(&up), CGEventFlags::MaskCommand);
                CGEvent::post(CGEventTapLocation::AnnotatedSessionEventTap, Some(&down));
                std::thread::sleep(Duration::from_millis(20));
                CGEvent::post(CGEventTapLocation::AnnotatedSessionEventTap, Some(&up));
            }
        });

        Ok(())
    }

    #[cfg(not(target_os = "macos"))]
    fn trigger_paste(&self) -> DomainResult<()> {
        Ok(())
    }

    #[cfg(target_os = "macos")]
    fn read_snapshot(&self) -> DomainResult<Option<RawClipboardCapture>> {
        use objc2_app_kit::{
            NSPasteboard, NSPasteboardTypeFileURL, NSPasteboardTypeHTML, NSPasteboardTypePNG,
            NSPasteboardTypeRTF, NSPasteboardTypeString, NSPasteboardTypeTIFF,
        };
        use objc2_foundation::NSURL;

        let pasteboard = NSPasteboard::generalPasteboard();

        let pasteboard_markers: Vec<String> = pasteboard
            .types()
            .map(|types| types.iter().map(|t| t.to_string()).collect())
            .unwrap_or_default();

        if pasteboard_markers.is_empty() {
            return Ok(None);
        }

        // Files (resolve macOS Finder file-reference URLs like `file:///.file/id=...` to real paths)
        let mut files = Vec::new();
        if let Some(url_str) = unsafe { pasteboard.stringForType(NSPasteboardTypeFileURL) } {
            let raw_url = url_str.to_string();
            if let Some(ns_url) = NSURL::URLWithString(&url_str)
                && let Some(path) = ns_url
                    .filePathURL()
                    .and_then(|u| u.path())
                    .or_else(|| ns_url.path())
            {
                let path_str = path.to_string();
                let path_obj = std::path::Path::new(&path_str);
                let name = path_obj
                    .file_name()
                    .map_or_else(|| path_str.clone(), |n| n.to_string_lossy().into_owned());
                let size_bytes = std::fs::metadata(&path_str).ok().map(|m| m.len());
                let mime_type = guess_mime_from_extension(path_obj).map(str::to_string);
                files.push(FileEntry {
                    name,
                    path: path_str,
                    size_bytes,
                    mime_type,
                });
            } else if !raw_url.is_empty() {
                files.push(FileEntry {
                    name: raw_url.clone(),
                    path: raw_url,
                    size_bytes: None,
                    mime_type: None,
                });
            }
        }

        // Images (PNG preferred, fallback TIFF)
        let image_png = if let Some(png_data) =
            unsafe { pasteboard.dataForType(NSPasteboardTypePNG) }
        {
            normalize_clipboard_image(&png_data.to_vec()).ok()
        } else if let Some(tiff_data) = unsafe { pasteboard.dataForType(NSPasteboardTypeTIFF) } {
            normalize_clipboard_image(&tiff_data.to_vec()).ok()
        } else {
            None
        };

        // Rich text (HTML or RTF)
        let rich_bytes = if let Some(html) = unsafe { pasteboard.dataForType(NSPasteboardTypeHTML) }
        {
            Some(("html".to_string(), html.to_vec()))
        } else {
            unsafe { pasteboard.dataForType(NSPasteboardTypeRTF) }
                .map(|rtf| ("rtf".to_string(), rtf.to_vec()))
        };

        // Plain text
        let plain_text = unsafe { pasteboard.stringForType(NSPasteboardTypeString) }
            .map(|s| s.to_string());

        let source_app = self.inspector.frontmost_app()?;

        Ok(Some(RawClipboardCapture {
            plain_text,
            rich_bytes,
            image_png,
            files,
            source_app,
            pasteboard_markers,
        }))
    }

    #[cfg(not(target_os = "macos"))]
    fn read_snapshot(&self) -> DomainResult<Option<RawClipboardCapture>> {
        Ok(None)
    }
}

#[cfg(target_os = "macos")]
fn guess_mime_from_extension(path: &std::path::Path) -> Option<&'static str> {
    let ext = path.extension()?.to_str()?.to_ascii_lowercase();
    match ext.as_str() {
        "png" => Some("image/png"),
        "jpg" | "jpeg" => Some("image/jpeg"),
        "webp" => Some("image/webp"),
        "gif" => Some("image/gif"),
        "tif" | "tiff" => Some("image/tiff"),
        "bmp" => Some("image/bmp"),
        "heic" | "heif" => Some("image/heic"),
        "mp4" | "m4v" => Some("video/mp4"),
        "mov" => Some("video/quicktime"),
        "webm" => Some("video/webm"),
        "mkv" => Some("video/x-matroska"),
        "avi" => Some("video/x-msvideo"),
        _ => None,
    }
}
