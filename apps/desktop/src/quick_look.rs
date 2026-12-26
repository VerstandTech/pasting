use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use gpui::{
    Animation, AnimationExt as _, App, Bounds, Context, FocusHandle, Focusable, FontWeight, Image,
    ImageSource, IntoElement, KeyDownEvent, ObjectFit, Window, div, ease_out_quint, img, point,
    prelude::*, px, size,
};
#[cfg(not(test))]
use gpui::{WindowBackgroundAppearance, WindowBounds, WindowKind, WindowOptions};
use pasting_application::PasteMode;
use pasting_domain::{BlobId, ClipPayload, ClipboardItem, ItemId};
#[cfg(not(test))]
use pasting_platform_macos::{
    MacOsTray, configure_front_window_as_popover, open_video_quick_look,
};

use crate::state::AppServices;
use crate::theme::{PlatformStyle, Theme};

/// Previewable media extracted from a selected `ClipboardItem` for Spacebar Quick Look.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MediaPreview {
    ImageBlob {
        item_id: ItemId,
        blob_id: BlobId,
        title: String,
        subtitle: String,
    },
    ImageFile {
        item_id: ItemId,
        path: PathBuf,
        title: String,
        subtitle: String,
    },
    VideoFile {
        item_id: ItemId,
        path: PathBuf,
        title: String,
        subtitle: String,
    },
}

/// Returns `Some(MediaPreview)` if the clipboard item is an image, a link with an `og:image`,
/// or a copied image/video file.
pub fn detect_media_preview(item: &ClipboardItem) -> Option<MediaPreview> {
    match &item.payload {
        ClipPayload::Image {
            blob_id,
            width,
            height,
            size_bytes,
            ..
        } => {
            let kb = (*size_bytes / 1024).max(1);
            Some(MediaPreview::ImageBlob {
                item_id: item.id,
                blob_id: blob_id.clone(),
                title: format!("Image · {width}×{height}"),
                subtitle: format!("{width} × {height} · {kb} KB · PNG"),
            })
        }
        ClipPayload::Link {
            url,
            title,
            og_image_blob_id: Some(blob_id),
            ..
        } => Some(MediaPreview::ImageBlob {
            item_id: item.id,
            blob_id: blob_id.clone(),
            title: title.clone().unwrap_or_else(|| url.clone()),
            subtitle: url.clone(),
        }),
        ClipPayload::Files { entries } => {
            for entry in entries {
                let path = PathBuf::from(&entry.path);
                let size_label = entry
                    .size_bytes
                    .map(format_file_size)
                    .unwrap_or_default();
                if is_video_path(&path, entry.mime_type.as_deref()) {
                    let ext = path
                        .extension()
                        .and_then(|e| e.to_str())
                        .map_or_else(|| "VIDEO".into(), str::to_ascii_uppercase);
                    let subtitle = if size_label.is_empty() {
                        ext
                    } else {
                        format!("{ext} · {size_label}")
                    };
                    return Some(MediaPreview::VideoFile {
                        item_id: item.id,
                        path,
                        title: entry.name.clone(),
                        subtitle,
                    });
                }
                if is_image_path(&path, entry.mime_type.as_deref()) {
                    let ext = path
                        .extension()
                        .and_then(|e| e.to_str())
                        .map_or_else(|| "IMAGE".into(), str::to_ascii_uppercase);
                    let subtitle = if size_label.is_empty() {
                        ext
                    } else {
                        format!("{ext} · {size_label}")
                    };
                    return Some(MediaPreview::ImageFile {
                        item_id: item.id,
                        path,
                        title: entry.name.clone(),
                        subtitle,
                    });
                }
            }
            None
        }
        _ => None,
    }
}

pub fn is_video_path(path: &Path, mime: Option<&str>) -> bool {
    if mime.is_some_and(|m| m.starts_with("video/")) {
        return true;
    }
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|ext| {
            matches!(
                ext.to_ascii_lowercase().as_str(),
                "mp4" | "mov" | "m4v" | "webm" | "mkv" | "avi"
            )
        })
}

pub fn is_image_path(path: &Path, mime: Option<&str>) -> bool {
    if mime.is_some_and(|m| m.starts_with("image/")) {
        return true;
    }
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|ext| {
            matches!(
                ext.to_ascii_lowercase().as_str(),
                "png" | "jpg" | "jpeg" | "webp" | "gif" | "tif" | "tiff" | "bmp"
            )
        })
}

pub fn format_file_size(bytes: u64) -> String {
    if bytes >= 1024 * 1024 {
        let tenths = (bytes * 10) / (1024 * 1024);
        format!("{}.{} MB", tenths / 10, tenths % 10)
    } else {
        format!("{} KB", (bytes / 1024).max(1))
    }
}

/// Computes a large, centered Quick Look window frame (~78% of primary display).
pub fn compute_quick_look_bounds(display_bounds: Bounds<gpui::Pixels>) -> Bounds<gpui::Pixels> {
    let screen_w = f32::from(display_bounds.size.width);
    let screen_h = f32::from(display_bounds.size.height);
    let screen_x = f32::from(display_bounds.origin.x);
    let screen_y = f32::from(display_bounds.origin.y);

    let width = (screen_w * 0.78).clamp(680.0, 1360.0).min(screen_w - 48.0);
    let height = (screen_h * 0.78).clamp(480.0, 880.0).min(screen_h - 72.0);
    let origin_x = screen_x + (screen_w - width) / 2.0;
    let origin_y = screen_y + (screen_h - height) / 2.0;

    Bounds {
        origin: point(px(origin_x), px(origin_y)),
        size: size(px(width), px(height)),
    }
}

/// Large centered GPUI Quick Look window for high-resolution images and `og:image` previews.
pub struct ImageQuickLookView {
    services: Arc<AppServices>,
    focus_handle: FocusHandle,
    item_id: ItemId,
    title: String,
    subtitle: String,
    image: Arc<Image>,
    popover_window: Option<gpui::AnyWindowHandle>,
}

impl ImageQuickLookView {
    pub fn new(
        services: Arc<AppServices>,
        item_id: ItemId,
        title: String,
        subtitle: String,
        image: Arc<Image>,
        popover_window: Option<gpui::AnyWindowHandle>,
        cx: &mut Context<Self>,
    ) -> Self {
        Self {
            services,
            focus_handle: cx.focus_handle(),
            item_id,
            title,
            subtitle,
            image,
            popover_window,
        }
    }

    fn close_quick_look(&self, window: &mut Window, cx: &mut Context<Self>) {
        self.services.set_quick_look_open(false);
        window.remove_window();
        if let Some(popover) = self.popover_window {
            let _ = popover.update(cx, |_, popover_win, _| {
                popover_win.activate_window();
            });
        }
    }

    fn paste_and_close(&self, window: &mut Window, cx: &mut Context<Self>) {
        self.services.set_quick_look_open(false);
        if let Err(err) = self.services.paste_item(self.item_id, PasteMode::Original) {
            tracing::error!("quick look paste failed: {err}");
            return;
        }
        window.remove_window();
        if let Some(popover) = self.popover_window {
            let _ = popover.update(cx, |_, popover_win, _| {
                popover_win.remove_window();
            });
        }
        #[cfg(not(test))]
        MacOsTray::hide_app_to_restore_focus();
    }

    fn handle_key_down(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        match event.keystroke.key.as_str() {
            "space" | "escape" => {
                self.close_quick_look(window, cx);
            }
            "enter" => {
                self.paste_and_close(window, cx);
            }
            _ => {}
        }
    }
}

impl Focusable for ImageQuickLookView {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for ImageQuickLookView {
    #[allow(clippy::too_many_lines)]
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = Theme::resolve(window.appearance(), PlatformStyle::current());
        let p = theme.palette;
        let m = theme.metrics;

        div()
            .id("pasting-quick-look-root")
            .track_focus(&self.focus_handle)
            .on_key_down(cx.listener(Self::handle_key_down))
            .size_full()
            .flex()
            .flex_col()
            .rounded(px(m.shell_radius))
            .bg(Theme::color(p.shell_bg))
            .border_1()
            .border_color(Theme::color(p.shell_border))
            .shadow_lg()
            .overflow_hidden()
            .child(
                // Top header bar
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .gap_3()
                    .px_4()
                    .h(px(44.0))
                    .border_b_1()
                    .border_color(Theme::color(p.border_hairline))
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap_2()
                            .min_w_0()
                            .flex_1()
                            .child(
                                div()
                                    .text_sm()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(Theme::color(p.text_primary))
                                    .truncate()
                                    .child(self.title.clone()),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .font_family(m.mono_font)
                                    .text_color(Theme::color(p.text_muted))
                                    .truncate()
                                    .child(format!("· {}", self.subtitle)),
                            ),
                    )
                    .child(
                        div()
                            .id("btn-ql-close")
                            .size(px(26.0))
                            .rounded(px(m.control_radius))
                            .bg(Theme::color(p.btn_bg))
                            .border_1()
                            .border_color(Theme::color(p.btn_border))
                            .hover(move |s| {
                                s.bg(Theme::color(p.btn_hover))
                                    .text_color(Theme::color(p.text_primary))
                            })
                            .cursor_pointer()
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_xs()
                            .text_color(Theme::color(p.text_secondary))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.close_quick_look(window, cx);
                            }))
                            .child("×"),
                    ),
            )
            .child(
                // Hero full-size image stage
                div()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .bg(Theme::color(p.preview_card_bg))
                    .p_5()
                    .flex()
                    .items_center()
                    .justify_center()
                    .overflow_hidden()
                    .child(
                        img(ImageSource::Image(self.image.clone()))
                            .size_full()
                            .object_fit(ObjectFit::Contain)
                            .rounded(px(8.0)),
                    ),
            )
            .child(
                // Clean footer action bar
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .px_4()
                    .h(px(48.0))
                    .border_t_1()
                    .border_color(Theme::color(p.border_hairline))
                    .child(
                        div()
                            .id("btn-ql-paste")
                            .h(px(28.0))
                            .px_3()
                            .rounded(px(m.control_radius))
                            .bg(Theme::color(p.cta_bg))
                            .hover(move |s| s.bg(Theme::color(p.cta_hover)))
                            .cursor_pointer()
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_xs()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(Theme::color(p.cta_fg))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.paste_and_close(window, cx);
                            }))
                            .child(m.paste_label),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(Theme::color(p.text_muted))
                            .child("Press Space or Esc to close"),
                    ),
            )
            .with_animation(
                "quick-look-enter",
                Animation::new(Duration::from_millis(140)).with_easing(ease_out_quint()),
                gpui::Styled::opacity,
            )
    }
}

/// Opens the large centered Quick Look preview for an image or video item.
#[cfg(not(test))]
pub fn open_media_quick_look(
    services: Arc<AppServices>,
    media: MediaPreview,
    popover_window: gpui::AnyWindowHandle,
    cx: &mut App,
) {
    match media {
        MediaPreview::VideoFile { path, title, .. } => {
            services.set_quick_look_open(true);
            if let Err(err) = open_video_quick_look(&path, &title) {
                tracing::warn!("failed to open native video Quick Look: {err}");
                services.set_quick_look_open(false);
            }
        }
        MediaPreview::ImageBlob {
            item_id,
            blob_id,
            title,
            subtitle,
        } => {
            if let Some(image) = services.load_png_image(&blob_id) {
                open_image_quick_look_window(
                    services,
                    item_id,
                    title,
                    subtitle,
                    image,
                    popover_window,
                    cx,
                );
            }
        }
        MediaPreview::ImageFile {
            item_id,
            path,
            title,
            subtitle,
        } => {
            if let Some(image) = services.load_image_file(&path) {
                open_image_quick_look_window(
                    services,
                    item_id,
                    title,
                    subtitle,
                    image,
                    popover_window,
                    cx,
                );
            }
        }
    }
}

#[cfg(not(test))]
fn open_image_quick_look_window(
    services: Arc<AppServices>,
    item_id: ItemId,
    title: String,
    subtitle: String,
    image: Arc<Image>,
    popover_window: gpui::AnyWindowHandle,
    cx: &mut App,
) {
    let display_bounds = cx.primary_display().map_or_else(
        || Bounds {
            origin: point(px(0.0), px(0.0)),
            size: size(px(1440.0), px(900.0)),
        },
        |d| d.bounds(),
    );
    let bounds = compute_quick_look_bounds(display_bounds);
    services.set_quick_look_open(true);

    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        titlebar: None,
        focus: true,
        show: true,
        kind: WindowKind::PopUp,
        is_movable: true,
        is_resizable: true,
        is_minimizable: false,
        window_background: WindowBackgroundAppearance::Blurred,
        ..Default::default()
    };

    let services_release = services.clone();
    let services_err = services.clone();
    let task = cx.open_window(options, move |window, cx| {
        let view = cx.new(|cx| {
            cx.on_release(move |_, _| {
                services_release.set_quick_look_open(false);
            })
            .detach();
            ImageQuickLookView::new(
                services,
                item_id,
                title,
                subtitle,
                image,
                Some(popover_window),
                cx,
            )
        });
        let focus = view.read(cx).focus_handle(cx);
        window.focus(&focus, cx);
        view
    });

    cx.spawn(async move |cx| {
        if task.await.is_ok() {
            cx.update(|cx| {
                configure_front_window_as_popover();
                cx.activate(true);
            });
        } else {
            services_err.set_quick_look_open(false);
        }
    })
    .detach();
}

#[cfg(test)]
mod tests {
    use chrono::Utc;
    use pasting_domain::{ContentHash, DeviceId, FileEntry, HlcTimestamp};

    use super::*;

    fn dummy_item(payload: ClipPayload) -> ClipboardItem {
        ClipboardItem::capture(
            ContentHash::from_bytes(b"media-test"),
            payload,
            None,
            DeviceId::new("test-dev").unwrap(),
            "Mac",
            Utc::now(),
            HlcTimestamp::tick(None, 1_000, DeviceId::new("test-dev").unwrap()),
        )
    }

    #[test]
    fn detects_image_og_image_image_file_and_video_file_previews() {
        let blob = BlobId::from_bytes(b"png");
        let img_item = dummy_item(ClipPayload::Image {
            blob_id: blob.clone(),
            thumb_blob_id: None,
            width: 1546,
            height: 1426,
            mime_type: "image/png".into(),
            size_bytes: 512_000,
        });
        assert!(matches!(
            detect_media_preview(&img_item),
            Some(MediaPreview::ImageBlob { .. })
        ));

        let video_item = dummy_item(ClipPayload::Files {
            entries: vec![FileEntry {
                name: "demo.mov".into(),
                path: "/tmp/demo.mov".into(),
                size_bytes: Some(4_500_000),
                mime_type: Some("video/quicktime".into()),
            }],
        });
        assert!(matches!(
            detect_media_preview(&video_item),
            Some(MediaPreview::VideoFile { title, .. }) if title == "demo.mov"
        ));

        let img_file = dummy_item(ClipPayload::Files {
            entries: vec![FileEntry {
                name: "banner.webp".into(),
                path: "/tmp/banner.webp".into(),
                size_bytes: Some(98_000),
                mime_type: None,
            }],
        });
        assert!(matches!(
            detect_media_preview(&img_file),
            Some(MediaPreview::ImageFile { title, .. }) if title == "banner.webp"
        ));

        let og_link = dummy_item(ClipPayload::Link {
            url: "https://pinterest.com/pin/123".into(),
            title: Some("Design Inspiration".into()),
            description: None,
            favicon_blob_id: None,
            og_image_blob_id: Some(blob),
        });
        assert!(matches!(
            detect_media_preview(&og_link),
            Some(MediaPreview::ImageBlob { title, .. }) if title == "Design Inspiration"
        ));

        let text_item = dummy_item(ClipPayload::PlainText {
            text: "hello world".into(),
            char_count: 11,
            line_count: 1,
        });
        assert!(detect_media_preview(&text_item).is_none());
    }

    #[test]
    fn quick_look_bounds_are_large_and_centered_on_screen() {
        let display = Bounds {
            origin: point(px(0.0), px(0.0)),
            size: size(px(1440.0), px(900.0)),
        };
        let bounds = compute_quick_look_bounds(display);
        let w = f32::from(bounds.size.width);
        let h = f32::from(bounds.size.height);
        assert!(w > 1000.0 && w < 1400.0);
        assert!(h > 650.0 && h < 860.0);
        // Centered horizontally and vertically
        assert!((f32::from(bounds.origin.x) - (1440.0 - w) / 2.0).abs() < 0.01);
        assert!((f32::from(bounds.origin.y) - (900.0 - h) / 2.0).abs() < 0.01);
    }

    #[gpui::test]
    fn desktop_e2e_image_quick_look_view_renders_and_closes_on_space(
        cx: &mut gpui::TestAppContext,
    ) {
        use pasting_domain::ports::ClipboardSource;
        use pasting_domain::{DomainResult, RawClipboardCapture};

        struct DummyClip;
        impl ClipboardSource for DummyClip {
            fn write_plain_text(&self, _text: &str) -> DomainResult<()> {
                Ok(())
            }
            fn write_rich_bytes(&self, _f: &str, _r: &[u8], _p: &str) -> DomainResult<()> {
                Ok(())
            }
            fn write_image_png(&self, _png: &[u8]) -> DomainResult<()> {
                Ok(())
            }
            fn trigger_paste(&self) -> DomainResult<()> {
                Ok(())
            }
            fn read_snapshot(&self) -> DomainResult<Option<RawClipboardCapture>> {
                Ok(None)
            }
        }

        let dir = tempfile::tempdir().unwrap();
        let services = AppServices::for_testing(dir.path(), Arc::new(DummyClip)).unwrap();
        let item_id = ItemId::new();
        let image = Arc::new(Image::from_bytes(
            gpui::ImageFormat::Png,
            include_bytes!("../assets/app-icon-256.png").to_vec(),
        ));
        services.set_quick_look_open(true);

        let (_view, cx) = cx.add_window_view(|window, cx| {
            let v = ImageQuickLookView::new(
                services.clone(),
                item_id,
                "Screenshot · 256×256".into(),
                "256 × 256 · PNG".into(),
                image,
                None,
                cx,
            );
            window.focus(&v.focus_handle, cx);
            v
        });

        assert!(services.is_quick_look_open());
        cx.simulate_keystrokes("space");
        assert!(!services.is_quick_look_open());
    }
}
