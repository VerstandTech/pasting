//! macOS native platform adapters (Phase 2):
//! - `NSPasteboard` change watcher + concealed/transient secret filtering
//! - `NSWorkspace` frontmost app detection + PNG icon extraction & dominant accent color
//! - Global hotkey (`Cmd+Shift+V`) via Carbon `RegisterEventHotKey`
//! - Native menu bar `NSStatusItem` tray + top-right screen anchor calculation
//! - Synthetic `Cmd+V` auto-paste via `CGEvent`

pub mod app_inspector;
pub mod clipboard;
pub mod color;
pub mod hotkey;
pub mod tray;

pub use app_inspector::MacOsAppInspector;
pub use clipboard::MacOsClipboard;
pub use hotkey::GlobalHotkeyBridge;
pub use tray::{
    MacOsTray, TrayAction, TrayAnchor, configure_app_as_accessory,
    configure_front_window_as_popover, set_application_icon,
};
