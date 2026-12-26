mod popover;
mod quick_look;
mod state;
mod theme;

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use gpui::{
    App, Bounds, Entity, Focusable, WindowBackgroundAppearance, WindowBounds, WindowHandle,
    WindowKind, WindowOptions, point, prelude::*, px, size,
};
use gpui_platform::application;
use pasting_application::CaptureOutcome;
use pasting_domain::ClipPayload;
use pasting_infra_local::{DEFAULT_UPDATE_MANIFEST_URL, UpdateState, check_for_update};
use pasting_platform_macos::{
    GlobalHotkeyBridge, MacOsTray, TrayAction, TrayAnchor, close_video_quick_look,
    configure_app_as_accessory, configure_front_window_as_popover, is_video_quick_look_open,
    remember_frontmost_app, set_application_icon,
};
use pasting_protocol::current_platform_key;

use crate::popover::{POPOVER_HEIGHT, POPOVER_WIDTH, SplitSpotlightPopover};
use crate::state::AppServices;
use crate::theme::PlatformStyle;

const APP_ICON_PNG: &[u8] = include_bytes!("../assets/app-icon.png");
const TRAY_ICON_PNG: &[u8] = include_bytes!("../assets/tray-icon@2x.png");

fn compute_top_right_bounds(tray: &MacOsTray, cx: &App) -> Bounds<gpui::Pixels> {
    let display_bounds = cx.primary_display().map_or_else(
        || Bounds {
            origin: point(px(0.0), px(0.0)),
            size: size(px(1440.0), px(900.0)),
        },
        |d| d.bounds(),
    );
    compute_bounds_from_anchor(display_bounds, tray.anchor_point(), PlatformStyle::current())
}

fn compute_bounds_from_anchor(
    display_bounds: Bounds<gpui::Pixels>,
    anchor: Option<TrayAnchor>,
    style: PlatformStyle,
) -> Bounds<gpui::Pixels> {
    let screen_w = f32::from(display_bounds.size.width);
    let screen_h = f32::from(display_bounds.size.height);
    let screen_x = f32::from(display_bounds.origin.x);
    let screen_y = f32::from(display_bounds.origin.y);
    let margin = 12.0_f32;

    let (origin_x, origin_y) = match style {
        PlatformStyle::MacOs => {
            if let Some(anchor) = anchor {
                // Right-align popover cleanly beneath the macOS menu bar tray icon
                #[allow(clippy::cast_possible_truncation)]
                let ideal_x = (anchor.center_x as f32) - POPOVER_WIDTH + 36.0;
                let min_x = screen_x + margin;
                let max_x = (screen_x + screen_w - POPOVER_WIDTH - margin).max(min_x);
                #[allow(clippy::cast_possible_truncation)]
                let top_y = (anchor.bottom_y as f32) + 6.0;
                (ideal_x.clamp(min_x, max_x), top_y)
            } else {
                let right_x = (screen_x + screen_w - POPOVER_WIDTH - margin).max(screen_x + margin);
                (right_x, screen_y + 34.0)
            }
        }
        PlatformStyle::Windows => {
            // Native Windows 11 Flyout placement: bottom-right directly above taskbar tray
            let right_x = (screen_x + screen_w - POPOVER_WIDTH - margin).max(screen_x + margin);
            let taskbar_clearance = 60.0_f32;
            let bottom_y = (screen_y + screen_h - POPOVER_HEIGHT - taskbar_clearance)
                .max(screen_y + margin);
            (right_x, bottom_y)
        }
    };

    Bounds {
        origin: point(px(origin_x), px(origin_y)),
        size: size(px(POPOVER_WIDTH), px(POPOVER_HEIGHT)),
    }
}

fn main() {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "pasting=info,info".into()),
        )
        .init();

    let services = match AppServices::initialize() {
        Ok(s) => s,
        Err(err) => {
            tracing::error!("Failed to initialize Pasting services: {err}");
            return;
        }
    };

    application().run(move |cx: &mut App| {
        configure_app_as_accessory();
        set_application_icon(APP_ICON_PNG);

        let tray = match MacOsTray::new(Some(TRAY_ICON_PNG)) {
            Ok(t) => Rc::new(t),
            Err(err) => {
                tracing::error!("Failed to create macOS menu bar tray icon: {err}");
                return;
            }
        };

        let hotkey = match GlobalHotkeyBridge::register_cmd_shift_v() {
            Ok(h) => Rc::new(h),
            Err(err) => {
                tracing::warn!("Could not register global Cmd+Shift+V hotkey: {err}");
                return;
            }
        };

        // Keep tray & hotkey alive and manage open/close popover window cleanly
        let active_window: Rc<RefCell<Option<WindowHandle<SplitSpotlightPopover>>>> =
            Rc::new(RefCell::new(None));
        let active_view: Rc<RefCell<Option<Entity<SplitSpotlightPopover>>>> =
            Rc::new(RefCell::new(None));

        // Start quietly as a menu bar tray icon only (no popup window on launch);
        // Pasting captures clips immediately and opens on Cmd+Shift+V or tray click.

        // Background loop 0: Auto-check for updates on app open and every 6 hours
        spawn_auto_update_loop(&services, &active_view, cx);

        // Background loop 1: Poll global Cmd+Shift+V hotkey and tray clicks/context menu (35ms)
        let services_hk = services.clone();
        let tray_hk = tray.clone();
        let hotkey_hk = hotkey.clone();
        let win_hk = active_window.clone();
        let view_hk = active_view.clone();

        cx.spawn(async move |cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(35))
                    .await;

                if hotkey_hk.poll_triggered() {
                    cx.update(|cx| {
                        toggle_popover(&services_hk, &tray_hk, &win_hk, &view_hk, cx);
                    });
                }

                while let Some(action) = tray_hk.take_action() {
                    cx.update(|cx| match action {
                        TrayAction::TogglePopover => {
                            toggle_popover(&services_hk, &tray_hk, &win_hk, &view_hk, cx);
                        }
                        TrayAction::OpenPopover => {
                            ensure_popover_open(&services_hk, &tray_hk, &win_hk, &view_hk, cx);
                        }
                        TrayAction::CheckForUpdates => {
                            trigger_manual_update_check(
                                &services_hk,
                                &tray_hk,
                                &win_hk,
                                &view_hk,
                                cx,
                            );
                        }
                        TrayAction::Quit => {
                            tracing::info!("quitting Pasting from tray menu");
                            cx.quit();
                        }
                    });
                }
            }
        })
        .detach();

        // Background loop 2: Watch NSPasteboard changeCount (180ms) and capture automatically
        spawn_clipboard_watcher_loop(&services, &active_view, cx);
    });
}

fn spawn_clipboard_watcher_loop(
    services: &Arc<AppServices>,
    active_view: &Rc<RefCell<Option<Entity<SplitSpotlightPopover>>>>,
    cx: &mut App,
) {
    let services_clip = services.clone();
    let view_clip = active_view.clone();
    let mut last_change_count = services_clip
        .clipboard
        .as_ref()
        .map_or(0, |c| c.change_count());

    cx.spawn(async move |cx| {
        loop {
            cx.background_executor()
                .timer(Duration::from_millis(180))
                .await;

            let Some(clip_adapter) = services_clip.clipboard.as_ref() else {
                continue;
            };
            let current = clip_adapter.change_count();
            if current != last_change_count {
                last_change_count = current;
                if clip_adapter.is_self_write(current) {
                    continue;
                }

                match services_clip.capture_current_clipboard() {
                    Ok(CaptureOutcome::Captured(item) | CaptureOutcome::Deduplicated(item)) => {
                        tracing::info!(
                            id = %item.id,
                            kind = ?item.kind(),
                            app = ?item.source_app.as_ref().map(|a| &a.display_name),
                            "captured clipboard entry"
                        );
                        cx.update(|cx| {
                            if let Some(view) = view_clip.borrow().as_ref() {
                                view.update(cx, |popover, cx| {
                                    popover.reload_items(cx);
                                });
                            }
                        });

                        // Enrich newly copied URLs in the background with og:image, title, & favicon
                        if let ClipPayload::Link {
                            url,
                            title: None,
                            og_image_blob_id: None,
                            ..
                        } = &item.payload
                            && services_clip.claim_link_enrichment(item.id)
                        {
                            let services_link = services_clip.clone();
                            let view_link = view_clip.clone();
                            let item_id = item.id;
                            let url = url.clone();
                            cx.spawn(async move |cx| {
                                let ok = cx
                                    .background_executor()
                                    .spawn(async move {
                                        services_link.enrich_link(item_id, &url)
                                    })
                                    .await;
                                if matches!(ok, Ok(true)) {
                                    cx.update(|cx| {
                                        if let Some(view) = view_link.borrow().as_ref() {
                                            view.update(cx, |popover, cx| {
                                                popover.reload_items(cx);
                                            });
                                        }
                                    });
                                }
                            })
                            .detach();
                        }
                    }
                    Ok(CaptureOutcome::Ignored) => {}
                    Err(err) => {
                        tracing::warn!("clipboard capture error: {err}");
                    }
                }
            }
        }
    })
    .detach();
}

fn spawn_auto_update_loop(
    services: &Arc<AppServices>,
    active_view: &Rc<RefCell<Option<Entity<SplitSpotlightPopover>>>>,
    cx: &mut App,
) {
    if std::env::var("PASTING_DISABLE_AUTO_UPDATE").as_deref() == Ok("1") {
        return;
    }

    let services_upd = services.clone();
    let view_upd = active_view.clone();
    let manifest_url = std::env::var("PASTING_UPDATE_URL")
        .unwrap_or_else(|_| DEFAULT_UPDATE_MANIFEST_URL.to_string());

    cx.spawn(async move |cx| {
        loop {
            let url = manifest_url.clone();
            let result = cx
                .background_executor()
                .spawn(async move {
                    check_for_update(&url, env!("CARGO_PKG_VERSION"), current_platform_key())
                })
                .await;

            match result {
                Ok(Some(info)) => {
                    tracing::info!(version = %info.version, "update available");
                    services_upd.set_update_state(UpdateState::Available(info));
                    cx.update(|cx| {
                        if let Some(view) = view_upd.borrow().as_ref() {
                            view.update(cx, |_, cx| cx.notify());
                        }
                    });
                }
                Ok(None) => tracing::debug!("Pasting is up to date"),
                Err(err) => tracing::debug!("auto-update check skipped: {err}"),
            }

            cx.background_executor()
                .timer(Duration::from_secs(6 * 3600))
                .await;
        }
    })
    .detach();
}

fn trigger_manual_update_check(
    services: &Arc<AppServices>,
    tray: &Rc<MacOsTray>,
    active_window: &Rc<RefCell<Option<WindowHandle<SplitSpotlightPopover>>>>,
    active_view: &Rc<RefCell<Option<Entity<SplitSpotlightPopover>>>>,
    cx: &mut App,
) {
    services.set_update_state(UpdateState::Checking);
    ensure_popover_open(services, tray, active_window, active_view, cx);
    if let Some(view) = active_view.borrow().as_ref() {
        view.update(cx, |_, cx| cx.notify());
    }

    let services_upd = services.clone();
    let view_upd = active_view.clone();
    let manifest_url = std::env::var("PASTING_UPDATE_URL")
        .unwrap_or_else(|_| DEFAULT_UPDATE_MANIFEST_URL.to_string());

    cx.spawn(async move |cx| {
        let result = cx
            .background_executor()
            .spawn(async move {
                check_for_update(
                    &manifest_url,
                    env!("CARGO_PKG_VERSION"),
                    current_platform_key(),
                )
            })
            .await;

        let next_state = match result {
            Ok(Some(info)) => {
                tracing::info!(version = %info.version, "manual update check found release");
                UpdateState::Available(info)
            }
            Ok(None) => {
                tracing::info!("manual update check: already up to date");
                UpdateState::UpToDate(env!("CARGO_PKG_VERSION").to_string())
            }
            Err(err) => {
                tracing::warn!("manual update check failed: {err}");
                UpdateState::Failed(err.to_string())
            }
        };

        services_upd.set_update_state(next_state);
        cx.update(|cx| {
            if let Some(view) = view_upd.borrow().as_ref() {
                view.update(cx, |_, cx| cx.notify());
            }
        });
    })
    .detach();
}

fn ensure_popover_open(
    services: &Arc<AppServices>,
    tray: &Rc<MacOsTray>,
    active_window: &Rc<RefCell<Option<WindowHandle<SplitSpotlightPopover>>>>,
    active_view: &Rc<RefCell<Option<Entity<SplitSpotlightPopover>>>>,
    cx: &mut App,
) {
    let existing = *active_window.borrow();
    if let Some(handle) = existing {
        let still_alive = handle
            .update(cx, |view, window, cx| {
                view.on_reopen(window, cx);
            })
            .is_ok();
        if still_alive {
            cx.activate(true);
            return;
        }
        *active_window.borrow_mut() = None;
        *active_view.borrow_mut() = None;
    }
    open_popover(services, tray, active_window, active_view, cx);
}

fn toggle_popover(
    services: &Arc<AppServices>,
    tray: &Rc<MacOsTray>,
    active_window: &Rc<RefCell<Option<WindowHandle<SplitSpotlightPopover>>>>,
    active_view: &Rc<RefCell<Option<Entity<SplitSpotlightPopover>>>>,
    cx: &mut App,
) {
    if let Some(handle) = active_window.borrow_mut().take() {
        *active_view.borrow_mut() = None;
        close_video_quick_look();
        services.set_quick_look_open(false);
        let was_open = handle
            .update(cx, |_, window, _| {
                window.remove_window();
            })
            .is_ok();
        if was_open {
            MacOsTray::hide_app_to_restore_focus();
            return;
        }
        // Stale handle from an already-closed popover (e.g. after Enter/Esc): open immediately.
    }
    open_popover(services, tray, active_window, active_view, cx);
}

fn open_popover(
    services: &Arc<AppServices>,
    tray: &Rc<MacOsTray>,
    active_window: &Rc<RefCell<Option<WindowHandle<SplitSpotlightPopover>>>>,
    active_view: &Rc<RefCell<Option<Entity<SplitSpotlightPopover>>>>,
    cx: &mut App,
) {
    // Capture whichever app currently holds the user's cursor before Pasting unhides/activates
    remember_frontmost_app();
    cx.activate(true);

    let bounds = compute_top_right_bounds(tray, cx);
    let services_clone = services.clone();
    let win_slot = active_window.clone();
    let view_slot = active_view.clone();

    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        titlebar: None,
        focus: true,
        show: true,
        kind: WindowKind::PopUp,
        is_movable: false,
        is_resizable: false,
        is_minimizable: false,
        window_background: WindowBackgroundAppearance::Blurred,
        ..Default::default()
    };

    let task = cx.open_window(options, move |window, cx| {
        let win_slot_blur = win_slot.clone();
        let view_slot_blur = view_slot.clone();
        let win_slot_release = win_slot.clone();
        let view_slot_release = view_slot.clone();
        let services_blur = services_clone.clone();
        let was_activated = Rc::new(Cell::new(window.is_window_active()));

        let view = cx.new(|cx| {
            // Clear tracked window/view slots whenever the popover closes via Enter, Esc, or blur
            cx.on_release(move |_, _| {
                *win_slot_release.borrow_mut() = None;
                *view_slot_release.borrow_mut() = None;
            })
            .detach();

            // Auto-dismiss popover cleanly when user clicks outside into another app
            // (stays open while a Quick Look image/video preview window has focus)
            let was_activated_obs = was_activated.clone();
            cx.observe_window_activation(window, move |_this, window, _cx| {
                if window.is_window_active() {
                    was_activated_obs.set(true);
                } else if was_activated_obs.get()
                    && !services_blur.is_quick_look_open()
                    && !is_video_quick_look_open()
                {
                    *win_slot_blur.borrow_mut() = None;
                    *view_slot_blur.borrow_mut() = None;
                    window.remove_window();
                }
            })
            .detach();

            SplitSpotlightPopover::new(services_clone, cx)
        });

        let focus = view.read(cx).focus_handle(cx);
        window.focus(&focus, cx);
        view
    });

    let win_slot_ready = active_window.clone();
    let view_slot_ready = active_view.clone();

    cx.spawn(async move |cx| {
        if let Ok(handle) = task.await {
            cx.update(|cx| {
                configure_front_window_as_popover();
                cx.activate(true);
                if let Ok(entity) = handle.entity(cx) {
                    *view_slot_ready.borrow_mut() = Some(entity);
                }
                let _ = handle.update(cx, |view, window, cx| {
                    view.on_reopen(window, cx);
                });
                *win_slot_ready.borrow_mut() = Some(handle);
            });
        }
    })
    .detach();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn platform_bounds_anchor_top_right_on_macos_and_bottom_right_on_windows() {
        let display = Bounds {
            origin: point(px(0.0), px(0.0)),
            size: size(px(1280.0), px(800.0)),
        };

        // macOS: Far-right tray icon clamps cleanly inside the right margin below menu bar
        let clamped = compute_bounds_from_anchor(
            display,
            Some(TrayAnchor {
                center_x: 1260.0,
                bottom_y: 28.0,
            }),
            PlatformStyle::MacOs,
        );
        assert!((f32::from(clamped.origin.x) - (1280.0 - POPOVER_WIDTH - 12.0)).abs() < 0.01);
        assert!((f32::from(clamped.origin.y) - 34.0).abs() < 0.01);

        // macOS fallback without tray anchor hugs top-right
        let fallback = compute_bounds_from_anchor(display, None, PlatformStyle::MacOs);
        assert!((f32::from(fallback.origin.x) - (1280.0 - POPOVER_WIDTH - 12.0)).abs() < 0.01);
        assert!((f32::from(fallback.origin.y) - 34.0).abs() < 0.01);

        // Windows 11: Native Flyout hugs bottom-right directly above the taskbar
        let win_flyout = compute_bounds_from_anchor(display, None, PlatformStyle::Windows);
        assert!((f32::from(win_flyout.origin.x) - (1280.0 - POPOVER_WIDTH - 12.0)).abs() < 0.01);
        assert!((f32::from(win_flyout.origin.y) - (800.0 - POPOVER_HEIGHT - 60.0)).abs() < 0.01);
    }
}
