//! macOS native platform adapters (Phase 2):
//! - `NSPasteboard` change watcher + concealed/transient secret filtering
//! - `NSWorkspace` frontmost app detection + PNG icon extraction & dominant accent color
//! - Global hotkey (`Cmd+Shift+V`) via Carbon `RegisterEventHotKey`
//! - Native menu bar `NSStatusItem` tray + top-right screen anchor calculation
//! - Synthetic `Cmd+V` auto-paste via `CGEvent`

pub mod accessibility;
pub mod app_inspector;
pub mod clipboard;
pub mod color;
pub mod hotkey;
pub mod quick_look;
pub mod tray;

pub use accessibility::{
    is_accessibility_trusted, open_accessibility_settings, request_accessibility_permission,
};
pub use app_inspector::MacOsAppInspector;
pub use clipboard::MacOsClipboard;
pub use hotkey::GlobalHotkeyBridge;
pub use quick_look::{close_video_quick_look, is_video_quick_look_open, open_video_quick_look};
pub use tray::{
    MacOsTray, TrayAction, TrayAnchor, configure_app_as_accessory,
    configure_front_window_as_popover, remember_frontmost_app, set_application_icon,
};
