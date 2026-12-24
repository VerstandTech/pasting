//! macOS Accessibility permission checks and prompt helpers required for synthetic `Cmd+V`
//! auto-paste into other applications (Chrome, Firefox, Electron, Integromat/Make, etc.).

#[cfg(target_os = "macos")]
mod imp {
    use std::ffi::c_void;

    #[link(name = "ApplicationServices", kind = "framework")]
    unsafe extern "C" {
        fn AXIsProcessTrusted() -> bool;
        fn AXIsProcessTrustedWithOptions(options: *const c_void) -> bool;
        static kAXTrustedCheckOptionPrompt: *const c_void;
    }

    #[link(name = "CoreFoundation", kind = "framework")]
    unsafe extern "C" {
        static kCFBooleanTrue: *const c_void;
        fn CFDictionaryCreate(
            allocator: *const c_void,
            keys: *const *const c_void,
            values: *const *const c_void,
            num_values: isize,
            key_callbacks: *const c_void,
            value_callbacks: *const c_void,
        ) -> *const c_void;
        fn CFRelease(cf: *const c_void);
    }

    pub fn is_trusted() -> bool {
        // SAFETY: `AXIsProcessTrusted` takes no pointers and returns a plain C boolean.
        unsafe { AXIsProcessTrusted() }
    }

    pub fn request_permission_with_prompt() -> bool {
        // SAFETY: Constructs a 1-entry CFDictionary `{ kAXTrustedCheckOptionPrompt: kCFBooleanTrue }`,
        // passes it to `AXIsProcessTrustedWithOptions`, and immediately releases the dictionary.
        unsafe {
            let keys = [kAXTrustedCheckOptionPrompt];
            let values = [kCFBooleanTrue];
            let dict = CFDictionaryCreate(
                std::ptr::null(),
                keys.as_ptr(),
                values.as_ptr(),
                1,
                std::ptr::null(),
                std::ptr::null(),
            );
            if dict.is_null() {
                return AXIsProcessTrusted();
            }
            let trusted = AXIsProcessTrustedWithOptions(dict);
            CFRelease(dict);
            trusted
        }
    }

    pub fn open_system_settings() {
        let _ = std::process::Command::new("open")
            .arg("x-apple.systempreferences:com.apple.preference.security?Privacy_Accessibility")
            .spawn();
    }
}

/// Returns `true` when macOS Accessibility permission is granted (or on non-macOS targets).
pub fn is_accessibility_trusted() -> bool {
    #[cfg(target_os = "macos")]
    {
        imp::is_trusted()
    }
    #[cfg(not(target_os = "macos"))]
    {
        true
    }
}

/// Prompts macOS to show the native Accessibility permission dialog and register Pasting in
/// System Settings → Privacy & Security → Accessibility.
pub fn request_accessibility_permission() -> bool {
    #[cfg(target_os = "macos")]
    {
        imp::request_permission_with_prompt()
    }
    #[cfg(not(target_os = "macos"))]
    {
        true
    }
}

/// Opens macOS System Settings directly to Privacy & Security → Accessibility.
pub fn open_accessibility_settings() {
    #[cfg(target_os = "macos")]
    {
        imp::open_system_settings();
    }
}
