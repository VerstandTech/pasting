//! Native macOS `AVKit` / `AVPlayerView` floating Quick Look window for big hardware-accelerated
//! video playback on Spacebar preview, with clean Space/Esc dismissal and audio cleanup.

use std::path::Path;

use pasting_domain::DomainResult;

#[cfg(target_os = "macos")]
mod imp {
    use std::cell::RefCell;
    use std::path::Path;
    use std::sync::atomic::{AtomicBool, Ordering};

    use objc2::rc::Retained;
    use objc2::runtime::{AnyClass, AnyObject, Bool};
    use objc2::{MainThreadOnly, define_class, msg_send};
    use objc2_app_kit::{
        NSAppearance, NSAppearanceCustomization, NSAppearanceNameDarkAqua, NSBackingStoreType,
        NSEvent, NSScreen, NSWindow, NSWindowCollectionBehavior, NSWindowStyleMask,
    };
    use objc2_foundation::{MainThreadMarker, NSPoint, NSRect, NSSize, NSString, NSURL};
    use pasting_domain::{DomainError, DomainResult};

    #[link(name = "AVFoundation", kind = "framework")]
    unsafe extern "C" {}

    #[link(name = "AVKit", kind = "framework")]
    unsafe extern "C" {}

    static VIDEO_PREVIEW_OPEN: AtomicBool = AtomicBool::new(false);

    struct ActiveVideoSession {
        window: Retained<VideoPreviewWindow>,
        player: Retained<AnyObject>,
    }

    thread_local! {
        static ACTIVE_VIDEO: RefCell<Option<ActiveVideoSession>> = const { RefCell::new(None) };
    }

    pub struct VideoWindowIvars;

    define_class!(
        #[unsafe(super(NSWindow))]
        #[thread_kind = MainThreadOnly]
        #[name = "PastingVideoPreviewWindow"]
        #[ivars = VideoWindowIvars]
        pub struct VideoPreviewWindow;

        impl VideoPreviewWindow {
            #[unsafe(method(canBecomeKeyWindow))]
            fn can_become_key_window(&self) -> bool {
                true
            }

            #[unsafe(method(keyDown:))]
            fn key_down(&self, event: &NSEvent) {
                let code = event.keyCode();
                // Space (49) or Escape (53) closes Quick Look immediately
                if code == 49 || code == 53 {
                    close_video_quick_look();
                    return;
                }
                let _: () = unsafe { msg_send![super(self), keyDown: event] };
            }

            #[unsafe(method(cancelOperation:))]
            fn cancel_operation(&self, _sender: *mut AnyObject) {
                close_video_quick_look();
            }

            #[unsafe(method(close))]
            fn on_close(&self) {
                stop_active_player_only();
                let _: () = unsafe { msg_send![super(self), close] };
            }
        }
    );

    impl VideoPreviewWindow {
        fn new(mtm: MainThreadMarker, frame: NSRect) -> Retained<Self> {
            let style = NSWindowStyleMask::Titled
                | NSWindowStyleMask::Closable
                | NSWindowStyleMask::Resizable
                | NSWindowStyleMask::FullSizeContentView;
            let this = Self::alloc(mtm).set_ivars(VideoWindowIvars);
            // SAFETY: Standard NSWindow designated initializer called on main thread.
            unsafe {
                msg_send![
                    super(this),
                    initWithContentRect: frame,
                    styleMask: style,
                    backing: NSBackingStoreType::Buffered,
                    defer: Bool::NO
                ]
            }
        }
    }

    fn stop_active_player_only() {
        VIDEO_PREVIEW_OPEN.store(false, Ordering::SeqCst);
        ACTIVE_VIDEO.with(|slot| {
            if let Some(session) = slot.borrow_mut().take() {
                unsafe {
                    let _: () = msg_send![&*session.player, pause];
                    let null_item: *mut AnyObject = std::ptr::null_mut();
                    let _: () = msg_send![&*session.player, replaceCurrentItemWithPlayerItem: null_item];
                }
            }
        });
    }

    pub fn close_video_quick_look() {
        VIDEO_PREVIEW_OPEN.store(false, Ordering::SeqCst);
        ACTIVE_VIDEO.with(|slot| {
            if let Some(session) = slot.borrow_mut().take() {
                unsafe {
                    let _: () = msg_send![&*session.player, pause];
                    let null_item: *mut AnyObject = std::ptr::null_mut();
                    let _: () = msg_send![&*session.player, replaceCurrentItemWithPlayerItem: null_item];
                }
                session.window.orderOut(None);
            }
        });
    }

    pub fn is_video_quick_look_open() -> bool {
        VIDEO_PREVIEW_OPEN.load(Ordering::SeqCst)
    }

    pub fn open_video_quick_look(path: &Path, title: &str) -> DomainResult<()> {
        if !path.exists() {
            return Err(DomainError::Storage(format!(
                "video file no longer exists: {}",
                path.display()
            )));
        }

        let mtm = MainThreadMarker::new().ok_or_else(|| {
            DomainError::Platform("Video Quick Look must open on the main thread".into())
        })?;

        close_video_quick_look();

        let av_player_cls = AnyClass::get(c"AVPlayer")
            .ok_or_else(|| DomainError::Platform("AVPlayer class unavailable".into()))?;
        let av_player_view_cls = AnyClass::get(c"AVPlayerView")
            .ok_or_else(|| DomainError::Platform("AVPlayerView class unavailable".into()))?;

        let path_str = path.to_string_lossy();
        let ns_path = NSString::from_str(&path_str);
        let file_url = NSURL::fileURLWithPath(&ns_path);

        // Compute large centered frame (~76% of primary screen, clamped cleanly)
        let screen_frame = NSScreen::mainScreen(mtm)
            .or_else(|| NSScreen::screens(mtm).firstObject())
            .map_or(
                NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(1440.0, 900.0)),
                |s| s.visibleFrame(),
            );
        let width = (screen_frame.size.width * 0.76).clamp(720.0, 1280.0);
        let height = (screen_frame.size.height * 0.76).clamp(480.0, 820.0);
        let origin_x = screen_frame.origin.x + (screen_frame.size.width - width) / 2.0;
        let origin_y = screen_frame.origin.y + (screen_frame.size.height - height) / 2.0;
        let frame = NSRect::new(NSPoint::new(origin_x, origin_y), NSSize::new(width, height));

        let window = VideoPreviewWindow::new(mtm, frame);
        let ns_title = NSString::from_str(&format!("{title}  —  Space or Esc to close"));
        window.setTitle(&ns_title);
        window.setTitlebarAppearsTransparent(true);
        window.setLevel(26); // Above popover (NSStatusWindowLevel + 1)
        window.setCollectionBehavior(
            NSWindowCollectionBehavior::CanJoinAllSpaces
                | NSWindowCollectionBehavior::FullScreenAuxiliary
                | NSWindowCollectionBehavior::Transient,
        );
        window.setHasShadow(true);
        unsafe {
            window.setReleasedWhenClosed(false);
            if let Some(dark) = NSAppearance::appearanceNamed(NSAppearanceNameDarkAqua) {
                window.setAppearance(Some(&dark));
            }
        }

        // Create AVPlayer + AVPlayerView and attach to window contentView
        let player: Retained<AnyObject> = unsafe {
            let ptr: *mut AnyObject = msg_send![av_player_cls, playerWithURL: &*file_url];
            Retained::retain(ptr)
                .ok_or_else(|| DomainError::Platform("AVPlayer::playerWithURL failed".into()))?
        };

        let content_bounds = NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(width, height));
        unsafe {
            let view_alloc: *mut AnyObject = msg_send![av_player_view_cls, alloc];
            let player_view: *mut AnyObject =
                msg_send![view_alloc, initWithFrame: content_bounds];
            if player_view.is_null() {
                return Err(DomainError::Platform("AVPlayerView initWithFrame failed".into()));
            }
            let _: () = msg_send![player_view, setPlayer: &*player];
            // AVPlayerViewControlsStyleFloating (2) gives sleek macOS floating playback controls
            let _: () = msg_send![player_view, setControlsStyle: 2_isize];
            let _: () = msg_send![player_view, setShowsFullScreenToggleButton: Bool::YES];
            let _: () = msg_send![&*window, setContentView: player_view];
            let _: () = msg_send![player_view, release];
            let _: () = msg_send![&*player, play];
        }

        window.makeKeyAndOrderFront(None);
        VIDEO_PREVIEW_OPEN.store(true, Ordering::SeqCst);

        ACTIVE_VIDEO.with(|slot| {
            *slot.borrow_mut() = Some(ActiveVideoSession { window, player });
        });

        Ok(())
    }
}

/// Opens a large centered native video preview player for `path` (macOS `AVKit` floating player;
/// system default player fallback on Windows/Linux).
pub fn open_video_quick_look(path: &Path, title: &str) -> DomainResult<()> {
    #[cfg(target_os = "macos")]
    {
        imp::open_video_quick_look(path, title)
    }
    #[cfg(target_os = "windows")]
    {
        let _ = title;
        let _ = std::process::Command::new("cmd")
            .args(["/C", "start", ""])
            .arg(path)
            .spawn();
        Ok(())
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        let _ = title;
        let _ = std::process::Command::new("xdg-open").arg(path).spawn();
        Ok(())
    }
}

/// Closes any currently open native video preview window and stops audio playback.
pub fn close_video_quick_look() {
    #[cfg(target_os = "macos")]
    imp::close_video_quick_look();
}

/// Returns `true` while the native macOS video Quick Look window is open.
pub fn is_video_quick_look_open() -> bool {
    #[cfg(target_os = "macos")]
    {
        imp::is_video_quick_look_open()
    }
    #[cfg(not(target_os = "macos"))]
    {
        false
    }
}
