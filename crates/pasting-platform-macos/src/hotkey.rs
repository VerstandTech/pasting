use global_hotkey::hotkey::{Code, HotKey, Modifiers};
use global_hotkey::{GlobalHotKeyEvent, GlobalHotKeyManager, HotKeyState};
use pasting_domain::{DomainError, DomainResult};

/// Registers the global `Cmd+Shift+V` shortcut (via Carbon on macOS — no Accessibility prompt).
///
/// Must be constructed on the main thread while an OS event loop is running (e.g. inside GPUI's
/// `application().run(...)`). Keep the struct alive for the lifetime of the app.
pub struct GlobalHotkeyBridge {
    _manager: GlobalHotKeyManager,
    hotkey_id: u32,
}

impl GlobalHotkeyBridge {
    pub fn register_cmd_shift_v() -> DomainResult<Self> {
        let manager = GlobalHotKeyManager::new()
            .map_err(|err| DomainError::Platform(format!("init GlobalHotKeyManager: {err}")))?;

        let hotkey = HotKey::new(Some(Modifiers::META | Modifiers::SHIFT), Code::KeyV);
        manager
            .register(hotkey)
            .map_err(|err| DomainError::Platform(format!("register Cmd+Shift+V hotkey: {err}")))?;

        Ok(Self {
            _manager: manager,
            hotkey_id: hotkey.id(),
        })
    }

    /// Drains any pending hotkey events and returns `true` if `Cmd+Shift+V` was pressed.
    pub fn poll_triggered(&self) -> bool {
        let mut triggered = false;
        while let Ok(event) = GlobalHotKeyEvent::receiver().try_recv() {
            if event.id == self.hotkey_id && event.state == HotKeyState::Pressed {
                triggered = true;
            }
        }
        triggered
    }
}
