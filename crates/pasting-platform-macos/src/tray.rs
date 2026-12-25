#[cfg(not(target_os = "macos"))]
use std::collections::VecDeque;
#[cfg(not(target_os = "macos"))]
use std::sync::{Arc, Mutex};

use pasting_domain::DomainResult;

/// Top-left screen coordinate anchor (GPUI coordinates: origin at top-left of primary screen)
/// pointing directly beneath the macOS menu bar tray icon.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TrayAnchor {
    pub center_x: f64,
    pub bottom_y: f64,
}

/// Actions emitted by left-clicking the tray icon or selecting an item from its right-click menu.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrayAction {
    TogglePopover,
    OpenPopover,
    CheckForUpdates,
    Quit,
}

#[cfg(target_os = "macos")]
mod imp {
    use std::cell::{OnceCell, RefCell};
    use std::collections::VecDeque;
    use std::sync::{Arc, Mutex};

    use objc2::rc::Retained;
    use objc2::runtime::AnyObject;
    use objc2::{AnyThread, DefinedClass, MainThreadOnly, define_class, msg_send, sel};
    use objc2_app_kit::{
        NSApplication, NSApplicationActivationOptions, NSApplicationActivationPolicy, NSEventMask,
        NSEventModifierFlags, NSEventType, NSImage, NSMenu, NSMenuItem, NSRunningApplication,
        NSScreen, NSStatusBar, NSStatusItem, NSVariableStatusItemLength, NSView,
        NSWindowCollectionBehavior, NSWorkspace,
    };
    use objc2_foundation::{
        MainThreadMarker, NSData, NSObject, NSObjectProtocol, NSPoint, NSSize, NSString,
    };
    use pasting_domain::{DomainError, DomainResult};

    use super::{TrayAction, TrayAnchor};

    thread_local! {
        /// Exact `NSRunningApplication` that held keyboard focus right before Pasting opened.
        static LAST_FRONTMOST_APP: RefCell<Option<Retained<NSRunningApplication>>> =
            const { RefCell::new(None) };
    }

    pub struct TrayHandlerIvars {
        actions: OnceCell<Arc<Mutex<VecDeque<TrayAction>>>>,
        menu: OnceCell<Retained<NSMenu>>,
    }

    define_class!(
        #[unsafe(super(NSObject))]
        #[thread_kind = MainThreadOnly]
        #[name = "PastingStatusBarHandler"]
        #[ivars = TrayHandlerIvars]
        pub struct StatusBarHandler;

        unsafe impl NSObjectProtocol for StatusBarHandler {}

        impl StatusBarHandler {
            #[unsafe(method(onStatusBarClick:))]
            fn on_status_bar_click(&self, sender: *mut AnyObject) {
                let mtm = self.mtm();
                let is_context_click = NSApplication::sharedApplication(mtm)
                    .currentEvent()
                    .is_some_and(|event| {
                        let kind = event.r#type();
                        kind == NSEventType::RightMouseUp
                            || kind == NSEventType::RightMouseDown
                            || (kind == NSEventType::LeftMouseUp
                                && event.modifierFlags().contains(NSEventModifierFlags::Control))
                    });

                if is_context_click {
                    if let Some(menu) = self.ivars().menu.get()
                        && !sender.is_null()
                    {
                        // SAFETY: AppKit invokes onStatusBarClick: with the NSStatusBarButton
                        // (an NSView subclass) as sender on the main thread.
                        let view: &NSView = unsafe { &*sender.cast::<NSView>() };
                        let anchor = NSPoint::new(0.0, view.bounds().size.height + 4.0);
                        let _ = menu.popUpMenuPositioningItem_atLocation_inView(
                            None,
                            anchor,
                            Some(view),
                        );
                    }
                    return;
                }

                self.push_action(TrayAction::TogglePopover);
            }

            #[unsafe(method(onMenuOpen:))]
            fn on_menu_open(&self, _sender: *mut AnyObject) {
                self.push_action(TrayAction::OpenPopover);
            }

            #[unsafe(method(onMenuCheckUpdates:))]
            fn on_menu_check_updates(&self, _sender: *mut AnyObject) {
                self.push_action(TrayAction::CheckForUpdates);
            }

            #[unsafe(method(onMenuQuit:))]
            fn on_menu_quit(&self, _sender: *mut AnyObject) {
                self.push_action(TrayAction::Quit);
            }
        }
    );

    impl StatusBarHandler {
        fn new(
            mtm: MainThreadMarker,
            actions: Arc<Mutex<VecDeque<TrayAction>>>,
        ) -> Retained<Self> {
            let this = Self::alloc(mtm).set_ivars(TrayHandlerIvars {
                actions: OnceCell::new(),
                menu: OnceCell::new(),
            });
            let obj: Retained<Self> = unsafe { msg_send![super(this), init] };
            let _ = obj.ivars().actions.set(actions);
            obj
        }

        fn set_menu(&self, menu: Retained<NSMenu>) {
            let _ = self.ivars().menu.set(menu);
        }

        fn push_action(&self, action: TrayAction) {
            if let Some(queue) = self.ivars().actions.get()
                && let Ok(mut guard) = queue.lock()
            {
                guard.push_back(action);
            }
        }
    }

    fn build_context_menu(mtm: MainThreadMarker, handler: &StatusBarHandler) -> Retained<NSMenu> {
        let menu = NSMenu::new(mtm);
        menu.setAutoenablesItems(false);

        let open_item = make_menu_item(mtm, "Open Pasting", "", handler, sel!(onMenuOpen:));
        let updates_item = make_menu_item(
            mtm,
            "Check for Updates…",
            "",
            handler,
            sel!(onMenuCheckUpdates:),
        );
        let quit_item = make_menu_item(mtm, "Quit Pasting", "q", handler, sel!(onMenuQuit:));

        menu.addItem(&open_item);
        menu.addItem(&NSMenuItem::separatorItem(mtm));
        menu.addItem(&updates_item);
        menu.addItem(&NSMenuItem::separatorItem(mtm));
        menu.addItem(&quit_item);
        menu
    }

    fn make_menu_item(
        mtm: MainThreadMarker,
        title: &str,
        key_equivalent: &str,
        handler: &StatusBarHandler,
        action: objc2::runtime::Sel,
    ) -> Retained<NSMenuItem> {
        let ns_title = NSString::from_str(title);
        let ns_key = NSString::from_str(key_equivalent);
        let item = unsafe {
            NSMenuItem::initWithTitle_action_keyEquivalent(
                NSMenuItem::alloc(mtm),
                &ns_title,
                Some(action),
                &ns_key,
            )
        };
        unsafe {
            item.setTarget(Some(handler));
        }
        item.setEnabled(true);
        item
    }

    pub struct MacOsTrayInner {
        status_item: Retained<NSStatusItem>,
        _handler: Retained<StatusBarHandler>,
        actions: Arc<Mutex<VecDeque<TrayAction>>>,
    }

    impl MacOsTrayInner {
        pub fn new(tray_icon_png: Option<&[u8]>) -> DomainResult<Self> {
            let mtm = MainThreadMarker::new().ok_or_else(|| {
                DomainError::Platform("MacOsTray must be created on the main thread".into())
            })?;

            let actions = Arc::new(Mutex::new(VecDeque::new()));
            let handler = StatusBarHandler::new(mtm, actions.clone());
            let menu = build_context_menu(mtm, &handler);
            handler.set_menu(menu);

            let status_bar = NSStatusBar::systemStatusBar();
            let status_item = status_bar.statusItemWithLength(NSVariableStatusItemLength);

            if let Some(button) = status_item.button(mtm) {
                let custom_img = tray_icon_png.and_then(|bytes| {
                    let data = NSData::with_bytes(bytes);
                    let img = NSImage::initWithData(NSImage::alloc(), &data)?;
                    img.setSize(NSSize::new(18.0, 18.0));
                    img.setTemplate(true);
                    Some(img)
                });

                if let Some(img) = custom_img {
                    button.setImage(Some(&img));
                } else {
                    let symbol_name = NSString::from_str("doc.on.clipboard");
                    let desc = NSString::from_str("Pasting Clipboard Manager");
                    if let Some(img) = NSImage::imageWithSystemSymbolName_accessibilityDescription(
                        &symbol_name,
                        Some(&desc),
                    ) {
                        img.setTemplate(true);
                        button.setImage(Some(&img));
                    } else {
                        let fallback = NSString::from_str("P");
                        button.setTitle(&fallback);
                    }
                }

                // Handle both left-click (toggle popover) and right-click (native context menu)
                let _ = button.sendActionOn(NSEventMask::LeftMouseUp | NSEventMask::RightMouseUp);
                unsafe {
                    button.setTarget(Some(&handler));
                    button.setAction(Some(sel!(onStatusBarClick:)));
                }
            }

            Ok(Self {
                status_item,
                _handler: handler,
                actions,
            })
        }

        pub fn take_action(&self) -> Option<TrayAction> {
            self.actions
                .lock()
                .ok()
                .and_then(|mut guard| guard.pop_front())
        }

        pub fn anchor_point(&self) -> Option<TrayAnchor> {
            let mtm = MainThreadMarker::new()?;
            let button = self.status_item.button(mtm)?;
            let window = button.window()?;
            let frame = window.frame();

            // Convert AppKit bottom-left screen coordinates to GPUI top-left coordinates
            let primary_height = NSScreen::screens(mtm)
                .firstObject()
                .map_or(900.0, |screen| screen.frame().size.height);

            let center_x = frame.origin.x + (frame.size.width / 2.0);
            let bottom_y = (primary_height - frame.origin.y).max(28.0);

            Some(TrayAnchor { center_x, bottom_y })
        }
    }

    pub fn configure_app_as_accessory() {
        if let Some(mtm) = MainThreadMarker::new() {
            let app = NSApplication::sharedApplication(mtm);
            app.setActivationPolicy(NSApplicationActivationPolicy::Accessory);
        }
    }

    pub fn set_application_icon(png_bytes: &[u8]) {
        if let Some(mtm) = MainThreadMarker::new() {
            let data = NSData::with_bytes(png_bytes);
            if let Some(img) = NSImage::initWithData(NSImage::alloc(), &data) {
                let app = NSApplication::sharedApplication(mtm);
                unsafe {
                    app.setApplicationIconImage(Some(&img));
                }
            }
        }
    }

    /// Configures the current GPUI popover window to float cleanly above all spaces & full-screen apps.
    pub fn configure_front_window_as_popover() {
        if let Some(mtm) = MainThreadMarker::new() {
            let app = NSApplication::sharedApplication(mtm);
            let windows = app.windows();
            for win in &windows {
                // Floating utility level above normal windows & full-screen apps
                win.setLevel(25); // NSStatusWindowLevel
                win.setCollectionBehavior(
                    NSWindowCollectionBehavior::CanJoinAllSpaces
                        | NSWindowCollectionBehavior::FullScreenAuxiliary
                        | NSWindowCollectionBehavior::Transient,
                );
                win.setHasShadow(true);
            }
        }
    }

    /// Captures whichever app is frontmost right before Pasting activates,
    /// so we can deterministically hand keyboard focus back to that exact app on paste.
    pub fn remember_frontmost_app() {
        let workspace = NSWorkspace::sharedWorkspace();
        let current = NSRunningApplication::currentApplication();
        if let Some(frontmost) = workspace.frontmostApplication()
            && !frontmost.isEqual(Some(&current))
        {
            LAST_FRONTMOST_APP.with(|slot| {
                *slot.borrow_mut() = Some(frontmost);
            });
        }
    }

    /// Hides Pasting cleanly and explicitly re-activates the previously focused application
    /// so macOS immediately restores cursor focus inside input fields before synthetic `Cmd+V`.
    pub fn hide_app_to_restore_previous_focus() {
        if let Some(mtm) = MainThreadMarker::new() {
            let app = NSApplication::sharedApplication(mtm);
            app.hide(None);
        }

        LAST_FRONTMOST_APP.with(|slot| {
            if let Some(prev_app) = slot.borrow_mut().take() {
                #[allow(deprecated)]
                let _ = prev_app.activateWithOptions(
                    NSApplicationActivationOptions::ActivateIgnoringOtherApps,
                );
            }
        });
    }
}

/// Native macOS menu bar tray icon (`NSStatusItem`) with left-click popover toggle,
/// right-click native menu (`Open Pasting`, `Check for Updates…`, `Quit Pasting`),
/// and exact top-right screen anchor coordinates.
pub struct MacOsTray {
    #[cfg(target_os = "macos")]
    inner: imp::MacOsTrayInner,
    #[cfg(not(target_os = "macos"))]
    actions: Arc<Mutex<VecDeque<TrayAction>>>,
}

impl MacOsTray {
    #[cfg(target_os = "macos")]
    pub fn new(tray_icon_png: Option<&[u8]>) -> DomainResult<Self> {
        Ok(Self {
            inner: imp::MacOsTrayInner::new(tray_icon_png)?,
        })
    }

    #[cfg(not(target_os = "macos"))]
    pub fn new(_tray_icon_png: Option<&[u8]>) -> DomainResult<Self> {
        Ok(Self {
            actions: Arc::new(Mutex::new(VecDeque::new())),
        })
    }

    #[cfg(target_os = "macos")]
    pub fn take_action(&self) -> Option<TrayAction> {
        self.inner.take_action()
    }

    #[cfg(not(target_os = "macos"))]
    pub fn take_action(&self) -> Option<TrayAction> {
        self.actions
            .lock()
            .ok()
            .and_then(|mut guard| guard.pop_front())
    }

    #[cfg(target_os = "macos")]
    pub fn anchor_point(&self) -> Option<TrayAnchor> {
        self.inner.anchor_point()
    }

    #[cfg(not(target_os = "macos"))]
    pub fn anchor_point(&self) -> Option<TrayAnchor> {
        None
    }

    #[cfg(target_os = "macos")]
    pub fn hide_app_to_restore_focus() {
        imp::hide_app_to_restore_previous_focus();
    }

    #[cfg(not(target_os = "macos"))]
    pub fn hide_app_to_restore_focus() {}
}

#[cfg(target_os = "macos")]
pub fn configure_app_as_accessory() {
    imp::configure_app_as_accessory();
}

#[cfg(not(target_os = "macos"))]
pub fn configure_app_as_accessory() {}

#[cfg(target_os = "macos")]
pub fn configure_front_window_as_popover() {
    imp::configure_front_window_as_popover();
}

#[cfg(not(target_os = "macos"))]
pub fn configure_front_window_as_popover() {}

#[cfg(target_os = "macos")]
pub fn set_application_icon(png_bytes: &[u8]) {
    imp::set_application_icon(png_bytes);
}

#[cfg(not(target_os = "macos"))]
pub fn set_application_icon(_png_bytes: &[u8]) {}

#[cfg(target_os = "macos")]
pub fn remember_frontmost_app() {
    imp::remember_frontmost_app();
}

#[cfg(not(target_os = "macos"))]
pub fn remember_frontmost_app() {}

#[cfg(test)]
mod tests {
    use std::collections::VecDeque;
    use std::sync::{Arc, Mutex};

    use super::*;

    #[test]
    fn tray_action_queue_preserves_fifo_order() {
        let queue = Arc::new(Mutex::new(VecDeque::new()));
        {
            let mut guard = queue.lock().expect("lock queue");
            guard.push_back(TrayAction::OpenPopover);
            guard.push_back(TrayAction::CheckForUpdates);
            guard.push_back(TrayAction::Quit);
        }

        let mut guard = queue.lock().expect("lock queue");
        assert_eq!(guard.pop_front(), Some(TrayAction::OpenPopover));
        assert_eq!(guard.pop_front(), Some(TrayAction::CheckForUpdates));
        assert_eq!(guard.pop_front(), Some(TrayAction::Quit));
        assert_eq!(guard.pop_front(), None);
    }
}
