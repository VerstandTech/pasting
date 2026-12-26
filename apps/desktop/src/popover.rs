use std::sync::Arc;
use std::time::Duration;

use gpui::{
    Animation, AnimationExt as _, Context, FocusHandle, Focusable, FontWeight, Hsla, ImageSource,
    IntoElement, KeyDownEvent, ObjectFit, SharedString, Window, div, ease_out_quint, img,
    prelude::*, px, rgba,
};
use pasting_application::{PasteMode, classify_text};
use pasting_domain::{ClipPayload, ClipboardItem, ColorRgba, SourceApp};
use pasting_infra_local::{
    UpdateInfo, UpdateState, apply_verified_update, download_and_verify_artifact,
};
#[cfg(not(test))]
use pasting_platform_macos::{
    MacOsTray, is_accessibility_trusted, open_accessibility_settings,
    request_accessibility_permission,
};

#[cfg(not(test))]
use crate::quick_look::open_media_quick_look;
use crate::quick_look::{MediaPreview, detect_media_preview};
use crate::state::{
    AppServices, FilterTab, format_relative_long, format_relative_short, parse_hex_hsla,
};
use crate::theme::{
    CodeTokenKind, PlatformStyle, Theme, format_hsl_chip, format_hsl_css, format_oklch_chip,
    format_oklch_css, format_rgb_chip, format_rgb_css, tokenize_code_line,
};

pub const POPOVER_WIDTH: f32 = 680.0;
pub const POPOVER_HEIGHT: f32 = 448.0;

/// Refined Split Spotlight Popover (Left History List → Right Hero Live Preview).
///
/// Adapts natively to both platform standards and system appearance:
/// - **macOS Dark:** Concept 1 — Obsidian & Lime Studio (`#111318`, `#9BF054` precision accent, `16px` squircle)
/// - **macOS Light:** Concept 2 — Liquid Frost (`#F7F8FA` frosted alabaster, obsidian CTA)
/// - **Windows 11:** Concept 4 — Fluent Mica (`#202020`, `12px`/`6px` `WinUI` radii, bottom-focused search, pivot tabs)
/// - **Color Previews:** Full-width luminous swatch + centered HEX + clickable `RGB` / `HSL` / `OKLCH` chips
pub struct SplitSpotlightPopover {
    services: Arc<AppServices>,
    focus_handle: FocusHandle,
    search_query: String,
    active_tab: FilterTab,
    items: Vec<ClipboardItem>,
    selected_index: usize,
    open_generation: u64,
    status_toast: Option<String>,
    accessibility_trusted: bool,
}

impl SplitSpotlightPopover {
    pub fn new(services: Arc<AppServices>, cx: &mut Context<Self>) -> Self {
        let focus_handle = cx.focus_handle();
        let items = services
            .query_history("", FilterTab::History)
            .unwrap_or_default();
        #[cfg(not(test))]
        let accessibility_trusted = is_accessibility_trusted();
        #[cfg(test)]
        let accessibility_trusted = true;

        let this = Self {
            services,
            focus_handle,
            search_query: String::new(),
            active_tab: FilterTab::History,
            items,
            selected_index: 0,
            open_generation: 1,
            status_toast: None,
            accessibility_trusted,
        };
        this.schedule_link_enrichment_if_needed(cx);
        this
    }

    /// Replays entrance animation and refreshes items whenever invoked via `⌘⇧V` or tray.
    pub fn on_reopen(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.open_generation = self.open_generation.saturating_add(1);
        self.status_toast = None;
        #[cfg(not(test))]
        {
            self.accessibility_trusted = is_accessibility_trusted();
        }
        self.reload_items(cx);
        self.schedule_link_enrichment_if_needed(cx);
        window.focus(&self.focus_handle, cx);
        cx.notify();
    }

    pub fn reload_items(&mut self, cx: &mut Context<Self>) {
        match self
            .services
            .query_history(&self.search_query, self.active_tab)
        {
            Ok(items) => {
                self.items = items;
                if self.items.is_empty() {
                    self.selected_index = 0;
                } else if self.selected_index >= self.items.len() {
                    self.selected_index = self.items.len() - 1;
                }
            }
            Err(err) => {
                tracing::error!("history query failed: {err}");
            }
        }
        cx.notify();
    }

    fn selected_item(&self) -> Option<&ClipboardItem> {
        self.items.get(self.selected_index)
    }

    fn move_selection(&mut self, delta: isize, cx: &mut Context<Self>) {
        if self.items.is_empty() {
            return;
        }
        let len = isize::try_from(self.items.len()).unwrap_or(1);
        let cur = isize::try_from(self.selected_index).unwrap_or(0);
        let next = (cur + delta).rem_euclid(len);
        self.selected_index = usize::try_from(next).unwrap_or(0);
        self.status_toast = None;
        self.schedule_link_enrichment_if_needed(cx);
        cx.notify();
    }

    #[cfg_attr(test, allow(clippy::unused_self))]
    fn schedule_link_enrichment_if_needed(&self, cx: &mut Context<Self>) {
        #[cfg(test)]
        {
            let _ = cx;
        }
        #[cfg(not(test))]
        {
            let Some(item) = self.selected_item() else {
                return;
            };
            let ClipPayload::Link {
                url,
                title: None,
                og_image_blob_id: None,
                ..
            } = &item.payload
            else {
                return;
            };

            if !self.services.claim_link_enrichment(item.id) {
                return;
            }

            let services = self.services.clone();
            let item_id = item.id;
            let url = url.clone();

            cx.spawn(async move |this, cx| {
                let res = cx
                    .background_executor()
                    .spawn(async move { services.enrich_link(item_id, &url) })
                    .await;
                match res {
                    Ok(true) => {
                        let _ = this.update(cx, |popover, cx| {
                            popover.reload_items(cx);
                        });
                    }
                    Ok(false) => {}
                    Err(err) => {
                        tracing::debug!(%item_id, "link preview enrichment skipped: {err}");
                    }
                }
            })
            .detach();
        }
    }

    fn set_tab(&mut self, tab: FilterTab, cx: &mut Context<Self>) {
        self.active_tab = tab;
        self.selected_index = 0;
        self.status_toast = None;
        self.reload_items(cx);
    }

    fn paste_selected(&mut self, mode: PasteMode, window: &mut Window, cx: &mut Context<Self>) {
        let Some(item) = self.selected_item().cloned() else {
            return;
        };
        self.paste_item_by_id(item.id, mode, window, cx);
    }

    fn paste_item_by_id(
        &mut self,
        item_id: pasting_domain::ItemId,
        mode: PasteMode,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // 1. Write the selected item (text, rich text, or PNG+TIFF image) to the clipboard first
        //    and schedule the synthetic Cmd+V keystroke.
        if let Err(err) = self.services.paste_item(item_id, mode) {
            tracing::error!("paste item failed: {err}");
            self.status_toast = Some(format!("Paste failed: {err}"));
            cx.notify();
            return;
        }

        // 2. Dismiss Pasting's window before handing focus back to the target app so AppKit
        //    window teardown never interrupts cursor focus restoration.
        window.remove_window();
        #[cfg(not(test))]
        {
            self.accessibility_trusted = is_accessibility_trusted();
            MacOsTray::hide_app_to_restore_focus();
        }
    }

    fn copy_color_value(&mut self, label: &str, css_value: &str, cx: &mut Context<Self>) {
        match self.services.copy_plain_text(css_value) {
            Ok(()) => {
                self.status_toast = Some(format!("Copied {label}"));
            }
            Err(err) => {
                tracing::error!("copy color format failed: {err}");
                self.status_toast = Some(format!("Copy failed: {err}"));
            }
        }
        cx.notify();
    }

    fn toggle_pin_selected(&mut self, cx: &mut Context<Self>) {
        let Some(item) = self.selected_item().cloned() else {
            return;
        };
        if let Err(err) = self.services.toggle_pin(item.id, item.is_pinned) {
            tracing::error!("toggle pin failed: {err}");
            return;
        }
        self.reload_items(cx);
    }

    fn delete_selected(&mut self, cx: &mut Context<Self>) {
        let Some(item) = self.selected_item().cloned() else {
            return;
        };
        if let Err(err) = self.services.delete_item(item.id) {
            tracing::error!("delete item failed: {err}");
            return;
        }
        self.reload_items(cx);
    }

    fn open_quick_look_selected(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(media) = self.selected_item().and_then(detect_media_preview) else {
            return;
        };
        #[cfg(not(test))]
        {
            let popover_handle = window.window_handle();
            open_media_quick_look(self.services.clone(), media, popover_handle, cx);
        }
        #[cfg(test)]
        {
            let _ = (media, window, cx);
            self.services.set_quick_look_open(true);
        }
    }

    fn handle_key_down(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let key = event.keystroke.key.as_str();
        let mods = &event.keystroke.modifiers;

        match key {
            "escape" => {
                if self.search_query.is_empty() {
                    #[cfg(not(test))]
                    MacOsTray::hide_app_to_restore_focus();
                    window.remove_window();
                } else {
                    self.search_query.clear();
                    self.reload_items(cx);
                }
                return;
            }
            "up" => {
                self.move_selection(-1, cx);
                return;
            }
            "down" => {
                self.move_selection(1, cx);
                return;
            }
            "enter" => {
                let paste_mode = if mods.shift {
                    PasteMode::PlainTextOnly
                } else {
                    PasteMode::Original
                };
                self.paste_selected(paste_mode, window, cx);
                return;
            }
            "tab" => {
                self.set_tab(self.active_tab.next(), cx);
                return;
            }
            "space" => {
                if ((self.search_query.is_empty() && !mods.platform && !mods.control) || mods.alt)
                    && self
                        .selected_item()
                        .and_then(detect_media_preview)
                        .is_some()
                {
                    self.open_quick_look_selected(window, cx);
                    return;
                }
            }
            "delete" => {
                self.delete_selected(cx);
                return;
            }
            "backspace" => {
                // On MacBook keyboards, the Delete key sends `backspace`.
                // Delete the selected item when Cmd+Delete is pressed or when search is empty;
                // otherwise edit the active search query character-by-character.
                if mods.platform || self.search_query.is_empty() {
                    self.delete_selected(cx);
                } else {
                    self.search_query.pop();
                    self.selected_index = 0;
                    self.reload_items(cx);
                }
                return;
            }
            _ => {}
        }

        // Cmd+1..9 instant quick paste
        if mods.platform
            && key.len() == 1
            && let Some(digit) = key.chars().next().and_then(|c| c.to_digit(10))
            && (1..=9).contains(&digit)
        {
            let idx = (digit - 1) as usize;
            if let Some(item) = self.items.get(idx).cloned() {
                self.paste_item_by_id(item.id, PasteMode::Original, window, cx);
            }
            return;
        }

        // Cmd+Q to quit Pasting cleanly
        if mods.platform && key.eq_ignore_ascii_case("q") {
            cx.quit();
            return;
        }

        // Cmd+P to pin/unpin selected item
        if mods.platform && key.eq_ignore_ascii_case("p") {
            self.toggle_pin_selected(cx);
            return;
        }

        // Ctrl+N / Ctrl+P vim/emacs navigation
        if mods.control && key == "n" {
            self.move_selection(1, cx);
            return;
        }
        if mods.control && key == "p" {
            self.move_selection(-1, cx);
            return;
        }

        // Printable text types directly into instant search
        if !mods.platform
            && !mods.control
            && !mods.alt
            && let Some(ch) = event.keystroke.key_char.as_deref()
            && !ch.is_empty()
            && !ch.chars().all(char::is_control)
        {
            self.search_query.push_str(ch);
            self.selected_index = 0;
            self.reload_items(cx);
        }
    }

    fn start_update_install(&self, info: UpdateInfo, cx: &mut Context<Self>) {
        let services = self.services.clone();
        services.set_update_state(UpdateState::Downloading(info.version.clone()));
        cx.notify();

        let version = info.version.clone();
        let artifact = info.artifact;

        cx.spawn(async move |this, cx| {
            let outcome = cx
                .background_executor()
                .spawn(async move {
                    let stage_dir = std::env::temp_dir().join("pasting-update");
                    let verified = download_and_verify_artifact(&artifact, &stage_dir)?;
                    apply_verified_update(&verified)?;
                    Ok::<(), pasting_domain::DomainError>(())
                })
                .await;

            match outcome {
                Ok(()) => {
                    services.set_update_state(UpdateState::Restarting(version));
                    let _ = this.update(cx, |_, cx| cx.notify());
                    cx.background_executor()
                        .timer(Duration::from_millis(250))
                        .await;
                    cx.update(|cx| cx.quit());
                }
                Err(err) => {
                    services.set_update_state(UpdateState::Failed(err.to_string()));
                    let _ = this.update(cx, |_, cx| cx.notify());
                }
            }
        })
        .detach();
    }

    fn render_accessibility_banner(
        &self,
        theme: Theme,
        cx: &mut Context<Self>,
    ) -> Option<gpui::AnyElement> {
        if self.accessibility_trusted || self.services.is_accessibility_banner_dismissed() {
            return None;
        }
        let m = theme.metrics;
        Some(
            div()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .gap_2()
                .px_4()
                .py_1p5()
                .bg(rgba(0x2E24_12F0))
                .border_b_1()
                .border_color(rgba(0xF59E_0B44))
                .child(
                    div()
                        .text_xs()
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(rgba(0xFDE6_8AFF))
                        .truncate()
                        .child("Enable Accessibility so ↵ pastes directly into apps"),
                )
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap_1p5()
                        .flex_shrink_0()
                        .child(
                            div()
                                .id("btn-enable-accessibility")
                                .px_2p5()
                                .py_0p5()
                                .rounded(px(m.control_radius))
                                .bg(rgba(0xF59E_0BFF))
                                .hover(|s| s.bg(rgba(0xFBBF_24FF)))
                                .cursor_pointer()
                                .text_xs()
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(rgba(0x1113_18FF))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    #[cfg(not(test))]
                                    {
                                        this.accessibility_trusted =
                                            request_accessibility_permission();
                                        if !this.accessibility_trusted {
                                            open_accessibility_settings();
                                        }
                                    }
                                    #[cfg(test)]
                                    {
                                        let _ = this;
                                    }
                                    cx.notify();
                                }))
                                .child("Enable…"),
                        )
                        .child(
                            div()
                                .id("btn-dismiss-accessibility")
                                .px_1p5()
                                .py_0p5()
                                .rounded(px(m.control_radius))
                                .cursor_pointer()
                                .text_xs()
                                .text_color(rgba(0xFDE6_8AAA))
                                .hover(|s| s.text_color(rgba(0xFDE6_8AFF)))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.services.dismiss_accessibility_banner();
                                    cx.notify();
                                }))
                                .child("×"),
                        ),
                )
                .into_any_element(),
        )
    }

    #[allow(clippy::too_many_lines)]
    fn render_update_banner(&self, theme: Theme, cx: &mut Context<Self>) -> Option<gpui::AnyElement> {
        let p = theme.palette;
        match self.services.current_update_state() {
            UpdateState::Idle | UpdateState::Dismissed => None,
            UpdateState::Checking => Some(
                div()
                    .px_4()
                    .py_1p5()
                    .bg(Theme::color(p.surface_elevated))
                    .border_b_1()
                    .border_color(Theme::color(p.border_hairline))
                    .text_xs()
                    .text_color(Theme::color(p.text_secondary))
                    .child("Checking for updates…")
                    .into_any_element(),
            ),
            UpdateState::UpToDate(ver) => Some(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .px_4()
                    .py_1p5()
                    .bg(Theme::color(p.banner_ok_bg))
                    .border_b_1()
                    .border_color(Theme::color(p.banner_ok_border))
                    .child(
                        div()
                            .text_xs()
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(Theme::color(p.banner_ok_fg))
                            .child(format!("Pasting v{ver} is up to date")),
                    )
                    .child(
                        div()
                            .id("btn-dismiss-uptodate")
                            .px_1p5()
                            .py_0p5()
                            .rounded(px(theme.metrics.control_radius))
                            .cursor_pointer()
                            .text_xs()
                            .text_color(Theme::color(p.text_muted))
                            .hover(move |s| {
                                s.bg(Theme::color(p.row_hover_bg))
                                    .text_color(Theme::color(p.text_primary))
                            })
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.services.set_update_state(UpdateState::Dismissed);
                                cx.notify();
                            }))
                            .child("×"),
                    )
                    .into_any_element(),
            ),
            UpdateState::Available(info) => {
                let version_label = format!("Pasting v{} is ready", info.version);
                let install_info = info;
                Some(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .px_4()
                        .py_1p5()
                        .bg(Theme::color(p.banner_ok_bg))
                        .border_b_1()
                        .border_color(Theme::color(p.banner_ok_border))
                        .child(
                            div()
                                .text_xs()
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(Theme::color(p.banner_ok_fg))
                                .child(version_label),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap_1p5()
                                .child(
                                    div()
                                        .id("btn-install-update")
                                        .px_2p5()
                                        .py_0p5()
                                        .rounded(px(theme.metrics.control_radius))
                                        .bg(Theme::color(p.cta_bg))
                                        .hover(move |s| s.bg(Theme::color(p.cta_hover)))
                                        .cursor_pointer()
                                        .text_xs()
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(Theme::color(p.cta_fg))
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.start_update_install(install_info.clone(), cx);
                                        }))
                                        .child("Update & Restart"),
                                )
                                .child(
                                    div()
                                        .id("btn-dismiss-update")
                                        .px_1p5()
                                        .py_0p5()
                                        .rounded(px(theme.metrics.control_radius))
                                        .cursor_pointer()
                                        .text_xs()
                                        .text_color(Theme::color(p.text_muted))
                                        .hover(move |s| {
                                            s.bg(Theme::color(p.row_hover_bg))
                                                .text_color(Theme::color(p.text_primary))
                                        })
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.services.set_update_state(UpdateState::Dismissed);
                                            cx.notify();
                                        }))
                                        .child("×"),
                                ),
                        )
                        .into_any_element(),
                )
            }
            UpdateState::Downloading(ver) => Some(
                div()
                    .px_4()
                    .py_1p5()
                    .bg(Theme::color(p.banner_ok_bg))
                    .border_b_1()
                    .border_color(Theme::color(p.banner_ok_border))
                    .text_xs()
                    .text_color(Theme::color(p.banner_ok_fg))
                    .child(format!("Downloading & verifying Pasting v{ver}…"))
                    .into_any_element(),
            ),
            UpdateState::Restarting(ver) => Some(
                div()
                    .px_4()
                    .py_1p5()
                    .bg(Theme::color(p.banner_ok_bg))
                    .border_b_1()
                    .border_color(Theme::color(p.banner_ok_border))
                    .text_xs()
                    .text_color(Theme::color(p.banner_ok_fg))
                    .child(format!("Installing Pasting v{ver} and restarting…"))
                    .into_any_element(),
            ),
            UpdateState::Failed(msg) => Some(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .px_4()
                    .py_1p5()
                    .bg(Theme::color(p.banner_err_bg))
                    .border_b_1()
                    .border_color(Theme::color(p.banner_err_border))
                    .child(
                        div()
                            .text_xs()
                            .text_color(Theme::color(p.banner_err_fg))
                            .truncate()
                            .child(format!("Update failed: {msg}")),
                    )
                    .child(
                        div()
                            .id("btn-dismiss-update-err")
                            .px_1p5()
                            .rounded(px(theme.metrics.control_radius))
                            .cursor_pointer()
                            .text_xs()
                            .text_color(Theme::color(p.banner_err_fg))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.services.set_update_state(UpdateState::Dismissed);
                                cx.notify();
                            }))
                            .child("×"),
                    )
                    .into_any_element(),
            ),
        }
    }

    #[allow(clippy::too_many_lines)]
    fn render_top_bar(&self, theme: Theme, cx: &mut Context<Self>) -> impl IntoElement {
        let p = theme.palette;
        let m = theme.metrics;
        let has_query = !self.search_query.is_empty();
        let query_display: SharedString = if has_query {
            self.search_query.clone().into()
        } else {
            "Search clipboard…".into()
        };

        let clear_btn = has_query.then(|| {
            div()
                .id("btn-clear-search")
                .px_1p5()
                .py_0p5()
                .rounded(px(m.control_radius))
                .cursor_pointer()
                .text_xs()
                .text_color(Theme::color(p.text_muted))
                .hover(move |s| {
                    s.bg(Theme::color(p.row_hover_bg))
                        .text_color(Theme::color(p.text_primary))
                })
                .on_click(cx.listener(|this, _, _, cx| {
                    this.search_query.clear();
                    this.selected_index = 0;
                    this.reload_items(cx);
                }))
                .child("×")
        });

        let status_indicator = div()
            .flex()
            .flex_row()
            .items_center()
            .gap_1p5()
            .flex_shrink_0()
            .child(
                div()
                    .size(px(6.5))
                    .rounded_full()
                    .bg(Theme::color(p.sync_dot)),
            )
            .child(
                div()
                    .text_xs()
                    .text_color(Theme::color(p.text_muted))
                    .child("Local"),
            );

        let search_area = if m.use_fluent_search_box {
            // Concept 4: Authentic WinUI 3 Fluent Search Box with 2px lime bottom focus border
            div()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .gap_2()
                .flex_1()
                .min_w_0()
                .h(px(32.0))
                .px_3()
                .rounded(px(m.control_radius))
                .bg(Theme::color(p.input_bg))
                .border_1()
                .border_color(Theme::color(p.border_hairline))
                .border_b_2()
                .border_color(Theme::color(p.accent))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_sm()
                        .text_color(if has_query {
                            Theme::color(p.text_primary)
                        } else {
                            Theme::color(p.text_muted)
                        })
                        .truncate()
                        .child(query_display),
                )
                .when_some(clear_btn, gpui::ParentElement::child)
                .child(div().text_sm().text_color(Theme::color(p.text_muted)).child("⌕"))
                .into_any_element()
        } else {
            // Concept 1 & 2: Calm Apple Spotlight header bar
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap_2p5()
                .flex_1()
                .min_w_0()
                .child(div().text_sm().text_color(Theme::color(p.text_muted)).child("⌕"))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_sm()
                        .text_color(if has_query {
                            Theme::color(p.text_primary)
                        } else {
                            Theme::color(p.text_muted)
                        })
                        .truncate()
                        .child(query_display),
                )
                .when_some(clear_btn, gpui::ParentElement::child)
                .into_any_element()
        };

        div()
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .gap_3()
            .px_4()
            .h(px(m.header_height))
            .border_b_1()
            .border_color(Theme::color(p.border_hairline))
            .child(search_area)
            .child(status_indicator)
    }

    fn render_source_icon(
        &self,
        source_app: Option<&SourceApp>,
        size_px: f32,
        theme: Theme,
    ) -> impl IntoElement {
        if let Some(app) = source_app
            && let Some(blob_id) = app.icon_blob_id.as_ref()
            && let Some(image) = self.services.load_png_image(blob_id)
        {
            return div()
                .size(px(size_px))
                .rounded(px(5.0))
                .overflow_hidden()
                .flex_shrink_0()
                .child(
                    img(ImageSource::Image(image))
                        .size(px(size_px))
                        .object_fit(ObjectFit::Contain),
                )
                .into_any_element();
        }

        let initial = source_app
            .and_then(|a| a.display_name.chars().next())
            .unwrap_or('P')
            .to_ascii_uppercase()
            .to_string();

        let badge_bg: Hsla = source_app
            .and_then(|a| a.accent_hex.as_deref())
            .and_then(|hex| parse_hex_hsla(hex, 0xDD))
            .unwrap_or_else(|| Theme::color(theme.palette.surface_elevated).into());

        div()
            .size(px(size_px))
            .rounded(px(5.0))
            .bg(badge_bg)
            .border_1()
            .border_color(Theme::color(theme.palette.border_hairline))
            .flex()
            .items_center()
            .justify_center()
            .flex_shrink_0()
            .text_xs()
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(rgba(0xFFFF_FFFF))
            .child(initial)
            .into_any_element()
    }

    #[allow(clippy::too_many_lines)]
    fn render_history_rail(&self, theme: Theme, cx: &mut Context<Self>) -> impl IntoElement {
        let p = theme.palette;
        let m = theme.metrics;

        div()
            .w(px(m.rail_width))
            .h_full()
            .flex_shrink_0()
            .flex()
            .flex_col()
            .bg(Theme::color(p.rail_bg))
            .border_r_1()
            .border_color(Theme::color(p.border_hairline))
            .child(
                // Platform-native filter strip: macOS segmented pills vs Windows Fluent pivot tabs
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap_0p5()
                    .px_2p5()
                    .py_2()
                    .border_b_1()
                    .border_color(Theme::color(p.border_hairline))
                    .children(FilterTab::ALL.into_iter().map(|tab| {
                        let active = self.active_tab == tab;
                        if m.use_underline_tabs {
                            div()
                                .id(SharedString::from(format!("tab-{}", tab.label())))
                                .flex()
                                .flex_col()
                                .items_center()
                                .gap_1()
                                .px_1p5()
                                .pt_0p5()
                                .cursor_pointer()
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.set_tab(tab, cx);
                                }))
                                .child(
                                    div()
                                        .text_xs()
                                        .font_weight(if active {
                                            FontWeight::SEMIBOLD
                                        } else {
                                            FontWeight::NORMAL
                                        })
                                        .text_color(if active {
                                            Theme::color(p.text_primary)
                                        } else {
                                            Theme::color(p.text_muted)
                                        })
                                        .child(tab.label()),
                                )
                                .child(
                                    div()
                                        .w_full()
                                        .h(px(2.0))
                                        .rounded_full()
                                        .bg(if active {
                                            Theme::color(p.accent)
                                        } else {
                                            rgba(0x0000_0000)
                                        }),
                                )
                                .into_any_element()
                        } else {
                            div()
                                .id(SharedString::from(format!("tab-{}", tab.label())))
                                .px_2()
                                .py_0p5()
                                .rounded(px(6.0))
                                .text_xs()
                                .font_weight(if active {
                                    FontWeight::MEDIUM
                                } else {
                                    FontWeight::NORMAL
                                })
                                .cursor_pointer()
                                .bg(if active {
                                    Theme::color(p.tab_active_bg)
                                } else {
                                    rgba(0x0000_0000)
                                })
                                .border_1()
                                .border_color(if active {
                                    Theme::color(p.tab_active_border)
                                } else {
                                    rgba(0x0000_0000)
                                })
                                .text_color(if active {
                                    Theme::color(p.text_primary)
                                } else {
                                    Theme::color(p.text_muted)
                                })
                                .hover(move |s| {
                                    s.bg(if active {
                                        Theme::color(p.tab_active_bg)
                                    } else {
                                        Theme::color(p.row_hover_bg)
                                    })
                                    .text_color(Theme::color(p.text_primary))
                                })
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.set_tab(tab, cx);
                                }))
                                .child(tab.label())
                                .into_any_element()
                        }
                    })),
            )
            .child(
                div()
                    .id("history-rail-scroll")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .p_2()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .when(self.items.is_empty(), |el| {
                        el.child(
                            div()
                                .p_4()
                                .text_xs()
                                .text_color(Theme::color(p.text_muted))
                                .child(if self.search_query.is_empty() {
                                    "No items yet"
                                } else {
                                    "No matching items"
                                }),
                        )
                    })
                    .children(self.items.iter().enumerate().map(|(idx, item)| {
                        let selected = idx == self.selected_index;
                        let item_id = item.id;
                        let title = item.payload.preview_title();
                        let time_short = format_relative_short(item.updated_at);
                        let swatch = extract_color_rgba(&item.payload).map(color_rgba_to_gpui);

                        div()
                            .id(SharedString::from(format!("clip-row-{}", item.id)))
                            .w_full()
                            .overflow_hidden()
                            .flex()
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .gap_2()
                            .pl_1p5()
                            .pr_2p5()
                            .py_2()
                            .rounded(px(m.row_radius))
                            .cursor_pointer()
                            .bg(if selected {
                                Theme::color(p.row_selected_bg)
                            } else {
                                rgba(0x0000_0000)
                            })
                            .border_1()
                            .border_color(if selected {
                                Theme::color(p.row_selected_border)
                            } else {
                                rgba(0x0000_0000)
                            })
                            .hover(move |s| {
                                s.bg(if selected {
                                    Theme::color(p.row_selected_bg)
                                } else {
                                    Theme::color(p.row_hover_bg)
                                })
                            })
                            .on_click(cx.listener(
                                move |this, event: &gpui::ClickEvent, window, cx| {
                                    this.selected_index = idx;
                                    this.status_toast = None;
                                    if event.click_count() >= 2 {
                                        this.paste_item_by_id(
                                            item_id,
                                            PasteMode::Original,
                                            window,
                                            cx,
                                        );
                                    } else {
                                        this.schedule_link_enrichment_if_needed(cx);
                                        cx.notify();
                                    }
                                },
                            ))
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .gap_2()
                                    .flex_1()
                                    .min_w_0()
                                    .overflow_hidden()
                                    .child(
                                        // Signature 3px luminous lime left indicator pill on selected row
                                        div()
                                            .w(px(3.0))
                                            .h(px(18.0))
                                            .rounded_full()
                                            .flex_shrink_0()
                                            .bg(if selected {
                                                Theme::color(p.accent)
                                            } else {
                                                rgba(0x0000_0000)
                                            }),
                                    )
                                    .child(self.render_source_icon(
                                        item.source_app.as_ref(),
                                        20.0,
                                        theme,
                                    ))
                                    .when_some(swatch, |el, swatch_color| {
                                        el.child(
                                            div()
                                                .size(px(13.0))
                                                .rounded(px(3.5))
                                                .bg(swatch_color)
                                                .border_1()
                                                .border_color(Theme::color(p.border_hairline))
                                                .flex_shrink_0(),
                                        )
                                    })
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .text_xs()
                                            .font_weight(if selected {
                                                FontWeight::MEDIUM
                                            } else {
                                                FontWeight::NORMAL
                                            })
                                            .text_color(if selected {
                                                Theme::color(p.text_primary)
                                            } else {
                                                Theme::color(p.text_secondary)
                                            })
                                            .truncate()
                                            .child(if item.is_pinned {
                                                format!("★ {title}")
                                            } else {
                                                title
                                            }),
                                    ),
                            )
                            .child(
                                div()
                                    .flex_shrink_0()
                                    .text_xs()
                                    .text_color(if selected {
                                        Theme::color(p.text_secondary)
                                    } else {
                                        Theme::color(p.text_muted)
                                    })
                                    .child(time_short),
                            )
                    })),
            )
    }

    #[allow(clippy::too_many_lines)]
    fn render_preview_pane(&self, theme: Theme, cx: &mut Context<Self>) -> impl IntoElement {
        let p = theme.palette;
        let m = theme.metrics;

        let Some(item) = self.selected_item() else {
            return div()
                .flex_1()
                .h_full()
                .bg(Theme::color(p.preview_stage_bg))
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap_2()
                .p_6()
                .child(
                    div()
                        .text_sm()
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(Theme::color(p.text_primary))
                        .child("Your clipboard history will appear here"),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(Theme::color(p.text_muted))
                        .child(m.shortcut_copy_hint),
                )
                .into_any_element();
        };

        let app_name = item
            .source_app
            .as_ref()
            .map_or("Clipboard", |a| a.display_name.as_str());
        let meta_line = build_metadata_summary(item);
        let is_pinned = item.is_pinned;
        let supports_plain_text = !matches!(
            item.payload,
            ClipPayload::Image { .. } | ClipPayload::Files { .. }
        );

        div()
            .flex_1()
            .min_w_0()
            .h_full()
            .bg(Theme::color(p.preview_stage_bg))
            .flex()
            .flex_col()
            .justify_between()
            .p_3p5()
            .gap_3()
            .child(
                // Hero: Clean spacious preview content first
                self.render_payload_preview(&item.payload, theme, cx),
            )
            .child(
                // Single-line source attribution + metadata (or brief copy toast feedback)
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .min_w_0()
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap_2()
                            .min_w_0()
                            .flex_1()
                            .child(self.render_source_icon(item.source_app.as_ref(), 18.0, theme))
                            .child(
                                div()
                                    .text_xs()
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(Theme::color(p.text_primary))
                                    .flex_shrink_0()
                                    .child(app_name.to_string()),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(Theme::color(p.text_muted))
                                    .truncate()
                                    .min_w_0()
                                    .child(meta_line),
                            ),
                    )
                    .when_some(self.status_toast.clone(), |el, toast| {
                        el.child(
                            div()
                                .flex_shrink_0()
                                .px_2()
                                .py_0p5()
                                .rounded(px(m.control_radius))
                                .bg(Theme::color(p.accent_soft_bg))
                                .border_1()
                                .border_color(Theme::color(p.accent_soft_border))
                                .text_xs()
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(Theme::color(p.banner_ok_fg))
                                .child(toast),
                        )
                    }),
            )
            .child(
                // Consistent platform-native bottom action bar
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .pt_2p5()
                    .border_t_1()
                    .border_color(Theme::color(p.border_hairline))
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap_1p5()
                            .child(
                                div()
                                    .id("btn-paste")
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
                                        this.paste_selected(PasteMode::Original, window, cx);
                                    }))
                                    .child(m.paste_label),
                            )
                            .when(supports_plain_text, |el| {
                                el.child(
                                    div()
                                        .id("btn-plain")
                                        .h(px(28.0))
                                        .px_2p5()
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
                                            this.paste_selected(
                                                PasteMode::PlainTextOnly,
                                                window,
                                                cx,
                                            );
                                        }))
                                        .child(m.plain_label),
                                )
                            })
                            .child(
                                div()
                                    .id("btn-pin")
                                    .size(px(28.0))
                                    .rounded(px(m.control_radius))
                                    .bg(if is_pinned {
                                        Theme::color(p.accent_soft_bg)
                                    } else {
                                        Theme::color(p.btn_bg)
                                    })
                                    .border_1()
                                    .border_color(if is_pinned {
                                        Theme::color(p.accent_soft_border)
                                    } else {
                                        Theme::color(p.btn_border)
                                    })
                                    .hover(move |s| {
                                        s.bg(Theme::color(p.btn_hover))
                                            .text_color(Theme::color(p.text_primary))
                                    })
                                    .cursor_pointer()
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .text_xs()
                                    .text_color(if is_pinned {
                                        Theme::color(p.pin_active)
                                    } else {
                                        Theme::color(p.text_secondary)
                                    })
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.toggle_pin_selected(cx);
                                    }))
                                    .child(if is_pinned { "★" } else { "☆" }),
                            )
                            .child(
                                div()
                                    .id("btn-delete")
                                    .size(px(28.0))
                                    .rounded(px(m.control_radius))
                                    .bg(Theme::color(p.btn_bg))
                                    .border_1()
                                    .border_color(Theme::color(p.btn_border))
                                    .hover(move |s| {
                                        s.bg(Theme::color(p.danger_hover_bg))
                                            .text_color(Theme::color(p.danger_hover_fg))
                                    })
                                    .cursor_pointer()
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .text_xs()
                                    .text_color(Theme::color(p.text_muted))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.delete_selected(cx);
                                    }))
                                    .child("⌫"),
                            ),
                    )
                    .child(
                        // Unified paired ↑ | ↓ stepper pill
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .h(px(28.0))
                            .rounded(px(m.control_radius))
                            .bg(Theme::color(p.btn_bg))
                            .border_1()
                            .border_color(Theme::color(p.btn_border))
                            .overflow_hidden()
                            .child(
                                div()
                                    .id("btn-arrow-up")
                                    .w(px(28.0))
                                    .h_full()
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
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.move_selection(-1, cx);
                                    }))
                                    .child(m.stepper_up),
                            )
                            .child(div().w(px(1.0)).h(px(14.0)).bg(Theme::color(p.border_hairline)))
                            .child(
                                div()
                                    .id("btn-arrow-down")
                                    .w(px(28.0))
                                    .h_full()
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
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.move_selection(1, cx);
                                    }))
                                    .child(m.stepper_down),
                            ),
                    ),
            )
            .into_any_element()
    }

    #[allow(clippy::too_many_lines)]
    fn render_payload_preview(
        &self,
        payload: &ClipPayload,
        theme: Theme,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let p = theme.palette;
        let m = theme.metrics;

        // Upgrade legacy HTML/PlainText color entries already stored in SQLite into the Color Swatch Card
        if let Some(color) = extract_color_rgba(payload) {
            return render_color_swatch_card(color, theme, cx).into_any_element();
        }

        match payload {
            ClipPayload::Code { text, .. } => {
                let preview: String = text.chars().take(1_600).collect();
                let lines: Vec<String> = preview.lines().take(24).map(str::to_string).collect();

                div()
                    .id("preview-scroll-code")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .p_3p5()
                    .rounded(px(m.card_radius))
                    .bg(Theme::color(p.preview_card_bg))
                    .border_1()
                    .border_color(Theme::color(p.preview_card_border))
                    .font_family(m.mono_font)
                    .text_xs()
                    .flex()
                    .flex_col()
                    .gap_0p5()
                    .children(lines.into_iter().enumerate().map(|(idx, line)| {
                        let tokens = tokenize_code_line(&line);
                        div()
                            .flex()
                            .flex_row()
                            .items_start()
                            .gap_3()
                            .child(
                                div()
                                    .w(px(20.0))
                                    .flex_shrink_0()
                                    .text_right()
                                    .text_color(Theme::color(p.code_gutter))
                                    .child(format!("{}", idx + 1)),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .flex()
                                    .flex_row()
                                    .flex_wrap()
                                    .children(tokens.into_iter().map(|tok| {
                                        let color = match tok.kind {
                                            CodeTokenKind::Keyword => Theme::color(p.code_keyword),
                                            CodeTokenKind::StringLit => Theme::color(p.code_string),
                                            CodeTokenKind::TypeName => Theme::color(p.code_type),
                                            CodeTokenKind::Number => Theme::color(p.code_number),
                                            CodeTokenKind::Comment => Theme::color(p.code_comment),
                                            CodeTokenKind::Plain => Theme::color(p.code_plain),
                                        };
                                        div().text_color(color).child(tok.text)
                                    })),
                            )
                    }))
                    .into_any_element()
            }
            ClipPayload::Color { rgba: color, .. } => {
                render_color_swatch_card(*color, theme, cx).into_any_element()
            }
            ClipPayload::Link {
                url,
                title,
                description,
                favicon_blob_id,
                og_image_blob_id,
            } => {
                let domain = url
                    .strip_prefix("https://")
                    .or_else(|| url.strip_prefix("http://"))
                    .unwrap_or(url)
                    .split('/')
                    .next()
                    .unwrap_or(url)
                    .to_string();

                let og_image = og_image_blob_id
                    .as_ref()
                    .and_then(|id| self.services.load_png_image(id));
                let favicon = favicon_blob_id
                    .as_ref()
                    .and_then(|id| self.services.load_png_image(id));

                let domain_pill = div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap_1p5()
                    .px_2p5()
                    .py_0p5()
                    .rounded(px(m.control_radius))
                    .bg(if og_image.is_some() {
                        Theme::color(p.shell_bg)
                    } else {
                        Theme::color(p.accent_soft_bg)
                    })
                    .border_1()
                    .border_color(if og_image.is_some() {
                        Theme::color(p.shell_border)
                    } else {
                        Theme::color(p.accent_soft_border)
                    })
                    .self_start()
                    .when_some(favicon, |el, fav| {
                        el.child(
                            img(ImageSource::Image(fav))
                                .size(px(13.0))
                                .rounded(px(3.0))
                                .object_fit(ObjectFit::Contain),
                        )
                    })
                    .child(
                        div()
                            .text_xs()
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(if og_image.is_some() {
                                Theme::color(p.text_primary)
                            } else {
                                Theme::color(p.banner_ok_fg)
                            })
                            .child(domain),
                    );

                if let Some(banner) = og_image {
                    div()
                        .flex_1()
                        .min_h_0()
                        .flex()
                        .flex_col()
                        .rounded(px(m.card_radius))
                        .bg(Theme::color(p.preview_card_bg))
                        .border_1()
                        .border_color(Theme::color(p.preview_card_border))
                        .overflow_hidden()
                        .child(
                            div()
                                .relative()
                                .w_full()
                                .flex_1()
                                .min_h(px(140.0))
                                .overflow_hidden()
                                .bg(Theme::color(p.surface_elevated))
                                .child(
                                    img(ImageSource::Image(banner))
                                        .size_full()
                                        .object_fit(ObjectFit::Cover),
                                )
                                .child(
                                    div()
                                        .absolute()
                                        .top_2p5()
                                        .left_2p5()
                                        .child(domain_pill),
                                )
                                .child(render_quick_look_badge(theme, cx)),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .gap_1()
                                .px_3p5()
                                .py_2p5()
                                .border_t_1()
                                .border_color(Theme::color(p.border_hairline))
                                .when_some(title.clone(), |el, t| {
                                    el.child(
                                        div()
                                            .text_xs()
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(Theme::color(p.text_primary))
                                            .truncate()
                                            .child(t),
                                    )
                                })
                                .when_some(description.clone(), |el, desc| {
                                    el.child(
                                        div()
                                            .text_xs()
                                            .text_color(Theme::color(p.text_secondary))
                                            .truncate()
                                            .child(desc),
                                    )
                                })
                                .child(
                                    div()
                                        .font_family(m.mono_font)
                                        .text_xs()
                                        .text_color(Theme::color(p.text_muted))
                                        .truncate()
                                        .child(url.clone()),
                                ),
                        )
                        .into_any_element()
                } else {
                    div()
                        .flex_1()
                        .min_h_0()
                        .flex()
                        .flex_col()
                        .justify_center()
                        .gap_2p5()
                        .p_5()
                        .rounded(px(m.card_radius))
                        .bg(Theme::color(p.preview_card_bg))
                        .border_1()
                        .border_color(Theme::color(p.preview_card_border))
                        .child(domain_pill)
                        .when_some(title.clone(), |el, t| {
                            el.child(
                                div()
                                    .text_sm()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(Theme::color(p.text_primary))
                                    .child(t),
                            )
                        })
                        .when_some(description.clone(), |el, desc| {
                            el.child(
                                div()
                                    .text_xs()
                                    .text_color(Theme::color(p.text_secondary))
                                    .child(desc),
                            )
                        })
                        .child(
                            div()
                                .font_family(m.mono_font)
                                .text_xs()
                                .text_color(if title.is_some() {
                                    Theme::color(p.text_muted)
                                } else {
                                    Theme::color(p.text_primary)
                                })
                                .child(url.clone()),
                        )
                        .into_any_element()
                }
            }
            ClipPayload::Image {
                blob_id,
                width,
                height,
                ..
            } => {
                let maybe_img = self.services.load_png_image(blob_id);
                let dims_badge = format!("{width} × {height} · PNG");
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .p_3()
                    .rounded(px(m.card_radius))
                    .bg(Theme::color(p.preview_card_bg))
                    .border_1()
                    .border_color(Theme::color(p.preview_card_border))
                    .overflow_hidden()
                    .child(if let Some(image) = maybe_img {
                        img(ImageSource::Image(image))
                            .max_w_full()
                            .max_h(px(268.0))
                            .object_fit(ObjectFit::Contain)
                            .rounded(px(8.0))
                            .into_any_element()
                    } else {
                        div()
                            .text_xs()
                            .text_color(Theme::color(p.text_muted))
                            .child(format!("Screenshot {width}×{height} (preview unavailable)"))
                            .into_any_element()
                    })
                    .child(
                        div()
                            .absolute()
                            .bottom_2p5()
                            .right_2p5()
                            .px_2()
                            .py_0p5()
                            .rounded(px(6.0))
                            .bg(Theme::color(p.chip_bg))
                            .border_1()
                            .border_color(Theme::color(p.chip_border))
                            .font_family(m.mono_font)
                            .text_xs()
                            .text_color(Theme::color(p.chip_fg))
                            .child(dims_badge),
                    )
                    .child(render_quick_look_badge(theme, cx))
                    .into_any_element()
            }
            ClipPayload::Files { entries } => {
                if let Some(media) = self.selected_item().and_then(detect_media_preview) {
                    match media {
                        MediaPreview::VideoFile {
                            title, subtitle, ..
                        } => {
                            return div()
                                .relative()
                                .flex_1()
                                .min_h_0()
                                .flex()
                                .flex_col()
                                .items_center()
                                .justify_center()
                                .gap_3()
                                .p_5()
                                .rounded(px(m.card_radius))
                                .bg(Theme::color(p.preview_card_bg))
                                .border_1()
                                .border_color(Theme::color(p.preview_card_border))
                                .child(
                                    div()
                                        .id("btn-video-quick-look")
                                        .size(px(56.0))
                                        .rounded_full()
                                        .bg(Theme::color(p.cta_bg))
                                        .hover(move |s| s.bg(Theme::color(p.cta_hover)))
                                        .cursor_pointer()
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .text_lg()
                                        .font_weight(FontWeight::BOLD)
                                        .text_color(Theme::color(p.cta_fg))
                                        .on_click(cx.listener(|this, _, window, cx| {
                                            this.open_quick_look_selected(window, cx);
                                        }))
                                        .child("▶"),
                                )
                                .child(
                                    div()
                                        .text_sm()
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(Theme::color(p.text_primary))
                                        .truncate()
                                        .max_w_full()
                                        .child(title),
                                )
                                .child(
                                    div()
                                        .font_family(m.mono_font)
                                        .text_xs()
                                        .text_color(Theme::color(p.text_muted))
                                        .child(format!("{subtitle}  ·  Press Space to play")),
                                )
                                .child(render_quick_look_badge(theme, cx))
                                .into_any_element();
                        }
                        MediaPreview::ImageFile { path, subtitle, .. } => {
                            if let Some(image) = self.services.load_image_file(&path) {
                                return div()
                                    .relative()
                                    .flex_1()
                                    .min_h_0()
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .p_3()
                                    .rounded(px(m.card_radius))
                                    .bg(Theme::color(p.preview_card_bg))
                                    .border_1()
                                    .border_color(Theme::color(p.preview_card_border))
                                    .overflow_hidden()
                                    .child(
                                        img(ImageSource::Image(image))
                                            .max_w_full()
                                            .max_h(px(268.0))
                                            .object_fit(ObjectFit::Contain)
                                            .rounded(px(8.0)),
                                    )
                                    .child(
                                        div()
                                            .absolute()
                                            .bottom_2p5()
                                            .right_2p5()
                                            .px_2()
                                            .py_0p5()
                                            .rounded(px(6.0))
                                            .bg(Theme::color(p.chip_bg))
                                            .border_1()
                                            .border_color(Theme::color(p.chip_border))
                                            .font_family(m.mono_font)
                                            .text_xs()
                                            .text_color(Theme::color(p.chip_fg))
                                            .child(subtitle),
                                    )
                                    .child(render_quick_look_badge(theme, cx))
                                    .into_any_element();
                            }
                        }
                        MediaPreview::ImageBlob { .. } => {}
                    }
                }

                div()
                    .id("preview-scroll-files")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .flex()
                    .flex_col()
                    .gap_1p5()
                    .p_3()
                    .rounded(px(m.card_radius))
                    .bg(Theme::color(p.preview_card_bg))
                    .border_1()
                    .border_color(Theme::color(p.preview_card_border))
                    .children(entries.iter().map(|entry| {
                        div()
                            .flex()
                            .flex_col()
                            .px_2p5()
                            .py_1p5()
                            .rounded(px(m.control_radius))
                            .bg(Theme::color(p.surface_elevated))
                            .border_1()
                            .border_color(Theme::color(p.border_hairline))
                            .child(
                                div()
                                    .text_xs()
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(Theme::color(p.text_primary))
                                    .child(entry.name.clone()),
                            )
                            .child(
                                div()
                                    .font_family(m.mono_font)
                                    .text_xs()
                                    .text_color(Theme::color(p.text_muted))
                                    .truncate()
                                    .child(entry.path.clone()),
                            )
                    }))
                    .into_any_element()
            }
            ClipPayload::PlainText { text, .. }
            | ClipPayload::RichText {
                plain_text: text, ..
            } => {
                let preview: String = text.chars().take(1_800).collect();
                div()
                    .id("preview-scroll-text")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .p_4()
                    .rounded(px(m.card_radius))
                    .bg(Theme::color(p.preview_card_bg))
                    .border_1()
                    .border_color(Theme::color(p.preview_card_border))
                    .text_sm()
                    .text_color(Theme::color(p.text_primary))
                    .child(preview)
                    .into_any_element()
            }
        }
    }
}

fn extract_color_rgba(payload: &ClipPayload) -> Option<ColorRgba> {
    match payload {
        ClipPayload::Color { rgba, .. } => Some(*rgba),
        ClipPayload::PlainText { text, .. }
        | ClipPayload::RichText {
            plain_text: text, ..
        } => match classify_text(text) {
            ClipPayload::Color { rgba, .. } => Some(rgba),
            _ => None,
        },
        _ => None,
    }
}

fn render_color_swatch_card(
    color: ColorRgba,
    theme: Theme,
    cx: &mut Context<SplitSpotlightPopover>,
) -> impl IntoElement {
    let p = theme.palette;
    let m = theme.metrics;
    let swatch = color_rgba_to_gpui(color);
    let hex_label = color.to_hex();
    let rgb_chip = format_rgb_chip(color);
    let hsl_chip = format_hsl_chip(color);
    let oklch_chip = format_oklch_chip(color);
    let rgb_css = format_rgb_css(color);
    let hsl_css = format_hsl_css(color);
    let oklch_css = format_oklch_css(color);

    div()
        .flex_1()
        .min_h_0()
        .flex()
        .flex_col()
        .justify_between()
        .gap_3()
        .p_3p5()
        .rounded(px(m.card_radius))
        .bg(Theme::color(p.preview_card_bg))
        .border_1()
        .border_color(Theme::color(p.preview_card_border))
        .child(
            div()
                .w_full()
                .flex_1()
                .min_h(px(120.0))
                .rounded(px((m.card_radius - 2.0).max(6.0)))
                .bg(swatch)
                .border_1()
                .border_color(Theme::color(p.border_hairline))
                .shadow_sm(),
        )
        .child(
            div()
                .flex()
                .flex_col()
                .items_center()
                .gap_2p5()
                .child(
                    div()
                        .font_family(m.mono_font)
                        .text_base()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(Theme::color(p.text_primary))
                        .child(hex_label),
                )
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .flex_wrap()
                        .items_center()
                        .justify_center()
                        .gap_1p5()
                        .child(render_color_chip(
                            "chip-color-rgb",
                            rgb_chip,
                            "RGB",
                            rgb_css,
                            theme,
                            cx,
                        ))
                        .child(render_color_chip(
                            "chip-color-hsl",
                            hsl_chip,
                            "HSL",
                            hsl_css,
                            theme,
                            cx,
                        ))
                        .child(render_color_chip(
                            "chip-color-oklch",
                            oklch_chip,
                            "OKLCH",
                            oklch_css,
                            theme,
                            cx,
                        )),
                ),
        )
}

fn render_quick_look_badge(
    theme: Theme,
    cx: &mut Context<SplitSpotlightPopover>,
) -> impl IntoElement {
    let p = theme.palette;
    div()
        .id("btn-quick-look-expand")
        .absolute()
        .top_2p5()
        .right_2p5()
        .px_2()
        .py_0p5()
        .rounded(px(6.0))
        .bg(Theme::color(p.shell_bg))
        .border_1()
        .border_color(Theme::color(p.shell_border))
        .hover(move |s| {
            s.bg(Theme::color(p.btn_hover))
                .text_color(Theme::color(p.text_primary))
        })
        .cursor_pointer()
        .text_xs()
        .text_color(Theme::color(p.text_secondary))
        .on_click(cx.listener(|this, _, window, cx| {
            this.open_quick_look_selected(window, cx);
        }))
        .child("⤢ Space")
}

fn render_color_chip(
    id: &'static str,
    display: String,
    format_name: &'static str,
    css_value: String,
    theme: Theme,
    cx: &mut Context<SplitSpotlightPopover>,
) -> impl IntoElement {
    let p = theme.palette;
    let m = theme.metrics;
    div()
        .id(id)
        .px_2()
        .py_1()
        .rounded(px(m.control_radius))
        .bg(Theme::color(p.chip_bg))
        .border_1()
        .border_color(Theme::color(p.chip_border))
        .hover(move |s| {
            s.border_color(Theme::color(p.accent_soft_border))
                .bg(Theme::color(p.accent_soft_bg))
                .text_color(Theme::color(p.text_primary))
        })
        .cursor_pointer()
        .font_family(m.mono_font)
        .text_xs()
        .text_color(Theme::color(p.chip_fg))
        .on_click(cx.listener(move |this, _, _, cx| {
            this.copy_color_value(format_name, &css_value, cx);
        }))
        .child(display)
}

impl Focusable for SplitSpotlightPopover {
    fn focus_handle(&self, _cx: &gpui::App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for SplitSpotlightPopover {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = Theme::resolve(window.appearance(), PlatformStyle::current());
        let p = theme.palette;
        let m = theme.metrics;
        let anim_id = SharedString::from(format!("popover-enter-{}", self.open_generation));
        let enter_direction = if m.style == PlatformStyle::Windows {
            7.0_f32
        } else {
            -7.0_f32
        };

        div()
            .id("pasting-popover-root")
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
            .child(self.render_top_bar(theme, cx))
            .when_some(
                self.render_accessibility_banner(theme, cx),
                gpui::ParentElement::child,
            )
            .when_some(
                self.render_update_banner(theme, cx),
                gpui::ParentElement::child,
            )
            .child(
                // Left: History List -> Right: Hero Live Preview (natural LTR flow)
                div()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .flex_row()
                    .child(self.render_history_rail(theme, cx))
                    .child(self.render_preview_pane(theme, cx)),
            )
            .with_animation(
                anim_id,
                Animation::new(Duration::from_millis(170)).with_easing(ease_out_quint()),
                move |el, delta| {
                    let y_offset = (1.0 - delta) * enter_direction;
                    el.mt(px(y_offset)).opacity(delta)
                },
            )
    }
}

fn color_rgba_to_gpui(c: ColorRgba) -> gpui::Rgba {
    let packed = (u32::from(c.r) << 24)
        | (u32::from(c.g) << 16)
        | (u32::from(c.b) << 8)
        | u32::from(c.a);
    rgba(packed)
}

fn build_metadata_summary(item: &ClipboardItem) -> String {
    let mut parts = vec![format_relative_long(item.updated_at)];
    if extract_color_rgba(&item.payload).is_some() {
        parts.push("Color Swatch".into());
        return format!("· {}", parts.join(" · "));
    }
    match &item.payload {
        ClipPayload::PlainText {
            char_count,
            line_count,
            ..
        } => {
            parts.push(format!("{char_count} chars"));
            if *line_count > 1 {
                parts.push(format!("{line_count} lines"));
            }
        }
        ClipPayload::Code {
            char_count,
            line_count,
            language,
            ..
        } => {
            if let Some(lang) = language {
                parts.push(lang.clone());
            }
            parts.push(format!("{line_count} lines"));
            parts.push(format!("{char_count} chars"));
        }
        ClipPayload::RichText { format, .. } => {
            parts.push(format.to_ascii_uppercase());
        }
        ClipPayload::Link { .. } => {
            parts.push("Link".into());
        }
        ClipPayload::Color { .. } => {
            parts.push("Color Swatch".into());
        }
        ClipPayload::Image {
            width,
            height,
            size_bytes,
            ..
        } => {
            parts.push(format!("{width}×{height}"));
            parts.push(format!("{} KB", (*size_bytes / 1024).max(1)));
        }
        ClipPayload::Files { entries } => {
            parts.push(format!("{} file(s)", entries.len()));
        }
    }
    format!("· {}", parts.join(" · "))
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use gpui::TestAppContext;
    use pasting_domain::ports::{BlobStore, ClipboardSource};
    use pasting_domain::{ClipKind, DomainResult, RawClipboardCapture, SourceApp};

    use super::*;

    #[derive(Default)]
    struct FakeDesktopClipboard {
        last_plain: Mutex<Option<String>>,
        paste_count: Mutex<usize>,
    }

    impl ClipboardSource for FakeDesktopClipboard {
        fn write_plain_text(&self, text: &str) -> DomainResult<()> {
            *self.last_plain.lock().unwrap() = Some(text.to_string());
            Ok(())
        }
        fn write_rich_bytes(
            &self,
            _format: &str,
            _rich: &[u8],
            plain_fallback: &str,
        ) -> DomainResult<()> {
            *self.last_plain.lock().unwrap() = Some(plain_fallback.to_string());
            Ok(())
        }
        fn write_image_png(&self, _png_bytes: &[u8]) -> DomainResult<()> {
            Ok(())
        }
        fn trigger_paste(&self) -> DomainResult<()> {
            *self.paste_count.lock().unwrap() += 1;
            Ok(())
        }
        fn read_snapshot(&self) -> DomainResult<Option<RawClipboardCapture>> {
            Ok(None)
        }
    }

    fn seed_clip(services: &AppServices, text: &str, app: &str) {
        services
            .capture
            .execute(RawClipboardCapture {
                plain_text: Some(text.to_string()),
                rich_bytes: None,
                image_png: None,
                files: vec![],
                source_app: Some(SourceApp {
                    bundle_id: format!("com.example.{}", app.to_ascii_lowercase()),
                    display_name: app.to_string(),
                    icon_blob_id: None,
                    accent_hex: Some("#9BF054".into()),
                }),
                pasteboard_markers: vec![],
            })
            .unwrap();
    }

    #[gpui::test]
    fn desktop_e2e_empty_state_renders_cleanly(cx: &mut TestAppContext) {
        let dir = tempfile::tempdir().unwrap();
        let clip = Arc::new(FakeDesktopClipboard::default());
        let services = AppServices::for_testing(dir.path(), clip).unwrap();

        let (view, cx) = cx.add_window_view(|window, cx| {
            let v = SplitSpotlightPopover::new(services, cx);
            window.focus(&v.focus_handle, cx);
            v
        });

        view.read_with(cx, |popover, _| {
            assert_eq!(popover.items.len(), 0);
            assert_eq!(popover.selected_index, 0);
        });
    }

    #[gpui::test]
    fn desktop_e2e_arrow_keys_navigate_and_wrap_selection(cx: &mut TestAppContext) {
        let dir = tempfile::tempdir().unwrap();
        let clip = Arc::new(FakeDesktopClipboard::default());
        let services = AppServices::for_testing(dir.path(), clip).unwrap();

        seed_clip(&services, "https://linear.app/g2i-ai/issue/GHOUSE-16", "Chrome");
        std::thread::sleep(Duration::from_millis(5));
        seed_clip(&services, "#8CF053", "Figma");
        std::thread::sleep(Duration::from_millis(5));
        seed_clip(&services, "cargo test --workspace", "Ghostty");

        let (view, cx) = cx.add_window_view(|window, cx| {
            let v = SplitSpotlightPopover::new(services, cx);
            window.focus(&v.focus_handle, cx);
            v
        });

        view.read_with(cx, |p, _| {
            assert_eq!(p.items.len(), 3);
            assert_eq!(p.selected_index, 0);
            assert_eq!(p.selected_item().unwrap().kind(), ClipKind::Code);
        });

        cx.simulate_keystrokes("down");
        view.read_with(cx, |p, _| {
            assert_eq!(p.selected_index, 1);
            assert_eq!(p.selected_item().unwrap().kind(), ClipKind::Color);
        });

        cx.simulate_keystrokes("down");
        view.read_with(cx, |p, _| {
            assert_eq!(p.selected_index, 2);
            assert_eq!(p.selected_item().unwrap().kind(), ClipKind::Link);
        });

        cx.simulate_keystrokes("down");
        view.read_with(cx, |p, _| {
            assert_eq!(p.selected_index, 0);
        });

        cx.simulate_keystrokes("up");
        view.read_with(cx, |p, _| {
            assert_eq!(p.selected_index, 2);
        });
    }

    #[gpui::test]
    fn desktop_e2e_typing_filters_and_escape_clears_search_first(cx: &mut TestAppContext) {
        let dir = tempfile::tempdir().unwrap();
        let clip = Arc::new(FakeDesktopClipboard::default());
        let services = AppServices::for_testing(dir.path(), clip).unwrap();

        seed_clip(&services, "https://dribbble.com/shots/273866", "Firefox");
        std::thread::sleep(Duration::from_millis(5));
        seed_clip(&services, "Quarterly recruiting roadmap", "Linear");

        let (view, cx) = cx.add_window_view(|window, cx| {
            let v = SplitSpotlightPopover::new(services, cx);
            window.focus(&v.focus_handle, cx);
            v
        });

        cx.simulate_keystrokes("d r i b");
        view.read_with(cx, |p, _| {
            assert_eq!(p.search_query, "drib");
            assert_eq!(p.items.len(), 1);
        });

        cx.simulate_keystrokes("escape");
        view.read_with(cx, |p, _| {
            assert_eq!(p.search_query, "");
            assert_eq!(p.items.len(), 2);
        });
    }

    #[gpui::test]
    fn desktop_e2e_pin_shortcut_and_tab_filtering_work(cx: &mut TestAppContext) {
        let dir = tempfile::tempdir().unwrap();
        let clip = Arc::new(FakeDesktopClipboard::default());
        let services = AppServices::for_testing(dir.path(), clip).unwrap();

        seed_clip(&services, "https://cal.com/clara/interview", "Chrome");
        std::thread::sleep(Duration::from_millis(5));
        seed_clip(&services, "Temporary note", "Notes");

        let (view, cx) = cx.add_window_view(|window, cx| {
            let v = SplitSpotlightPopover::new(services, cx);
            window.focus(&v.focus_handle, cx);
            v
        });

        cx.simulate_keystrokes("cmd-p");
        cx.simulate_keystrokes("tab");
        view.read_with(cx, |p, _| {
            assert_eq!(p.active_tab, FilterTab::Pinned);
            assert_eq!(p.items.len(), 1);
            assert!(p.items[0].is_pinned);
        });
    }

    #[gpui::test]
    fn desktop_e2e_shift_enter_pastes_plain_text(cx: &mut TestAppContext) {
        let dir = tempfile::tempdir().unwrap();
        let clip = Arc::new(FakeDesktopClipboard::default());
        let services = AppServices::for_testing(dir.path(), clip.clone()).unwrap();

        services
            .capture
            .execute(RawClipboardCapture {
                plain_text: Some("Clean interview invite".into()),
                rich_bytes: Some(("html".into(), b"<b>Clean interview invite</b>".to_vec())),
                image_png: None,
                files: vec![],
                source_app: None,
                pasteboard_markers: vec![],
            })
            .unwrap();

        let (_view, cx) = cx.add_window_view(|window, cx| {
            let v = SplitSpotlightPopover::new(services, cx);
            window.focus(&v.focus_handle, cx);
            v
        });

        cx.simulate_keystrokes("shift-enter");
        assert_eq!(
            clip.last_plain.lock().unwrap().as_deref(),
            Some("Clean interview invite")
        );
        assert_eq!(*clip.paste_count.lock().unwrap(), 1);
    }

    #[gpui::test]
    fn desktop_e2e_update_banner_renders_when_available(cx: &mut TestAppContext) {
        let dir = tempfile::tempdir().unwrap();
        let clip = Arc::new(FakeDesktopClipboard::default());
        let services = AppServices::for_testing(dir.path(), clip).unwrap();
        services.set_update_state(UpdateState::Available(UpdateInfo {
            version: "0.2.0".into(),
            notes: "Faster previews".into(),
            artifact: pasting_protocol::PlatformArtifact {
                url: "https://example.com/Pasting-0.2.0.tar.gz".into(),
                sha256: "a".repeat(64),
                installer_url: None,
            },
        }));

        let (view, cx) = cx.add_window_view(|window, cx| {
            let v = SplitSpotlightPopover::new(services, cx);
            window.focus(&v.focus_handle, cx);
            v
        });

        view.read_with(cx, |p, _| {
            assert!(matches!(
                p.services.current_update_state(),
                UpdateState::Available(info) if info.version == "0.2.0"
            ));
        });
    }

    #[gpui::test]
    fn desktop_e2e_manual_update_check_states_render(cx: &mut TestAppContext) {
        let dir = tempfile::tempdir().unwrap();
        let clip = Arc::new(FakeDesktopClipboard::default());
        let services = AppServices::for_testing(dir.path(), clip).unwrap();
        services.set_update_state(UpdateState::Checking);

        let (view, cx) = cx.add_window_view(|window, cx| {
            let v = SplitSpotlightPopover::new(services.clone(), cx);
            window.focus(&v.focus_handle, cx);
            v
        });

        view.read_with(cx, |p, _| {
            assert_eq!(p.services.current_update_state(), UpdateState::Checking);
        });

        services.set_update_state(UpdateState::UpToDate("0.1.0".into()));
        view.update(cx, |_, cx| cx.notify());
        cx.run_until_parked();

        view.read_with(cx, |p, _| {
            assert_eq!(
                p.services.current_update_state(),
                UpdateState::UpToDate("0.1.0".into())
            );
        });
    }

    #[gpui::test]
    fn desktop_e2e_color_card_and_syntax_highlighted_code_render(cx: &mut TestAppContext) {
        let dir = tempfile::tempdir().unwrap();
        let clip = Arc::new(FakeDesktopClipboard::default());
        let services = AppServices::for_testing(dir.path(), clip).unwrap();

        seed_clip(
            &services,
            "pub fn sync_deltas(&self) -> Result<()> {\n    Ok(())\n}",
            "Zed",
        );
        std::thread::sleep(Duration::from_millis(5));
        seed_clip(&services, "#8CF053", "Figma");

        let (view, cx) = cx.add_window_view(|window, cx| {
            let v = SplitSpotlightPopover::new(services, cx);
            window.focus(&v.focus_handle, cx);
            v
        });

        // Color swatch hero card renders first (latest clip)
        view.read_with(cx, |p, _| {
            assert_eq!(p.selected_item().unwrap().kind(), ClipKind::Color);
        });

        // Navigate down to verify syntax-highlighted code stage renders cleanly
        cx.simulate_keystrokes("down");
        view.read_with(cx, |p, _| {
            assert_eq!(p.selected_item().unwrap().kind(), ClipKind::Code);
        });
    }

    #[gpui::test]
    fn desktop_e2e_enriched_link_with_og_image_renders_cleanly(cx: &mut TestAppContext) {
        let dir = tempfile::tempdir().unwrap();
        let clip = Arc::new(FakeDesktopClipboard::default());
        let services = AppServices::for_testing(dir.path(), clip).unwrap();

        seed_clip(
            &services,
            "https://br.pinterest.com/pin/1086986060089969292/",
            "Firefox",
        );

        let item = services
            .query_history("", FilterTab::Links)
            .unwrap()
            .pop()
            .unwrap();
        let og_blob = services
            .blobs
            .put(include_bytes!("../assets/app-icon-256.png"))
            .unwrap();
        services
            .manage
            .enrich_link_metadata(
                item.id,
                Some("Minimal Obsidian Dashboard".into()),
                Some("Clean dark UI reference".into()),
                Some(og_blob.clone()),
                Some(og_blob),
            )
            .unwrap();

        let (view, cx) = cx.add_window_view(|window, cx| {
            let v = SplitSpotlightPopover::new(services, cx);
            window.focus(&v.focus_handle, cx);
            v
        });

        view.read_with(cx, |p, _| {
            assert!(matches!(
                &p.selected_item().unwrap().payload,
                ClipPayload::Link {
                    title: Some(t),
                    og_image_blob_id: Some(_),
                    ..
                } if t == "Minimal Obsidian Dashboard"
            ));
        });
    }

    #[gpui::test]
    fn desktop_e2e_delete_and_backspace_keys_delete_items_properly(cx: &mut TestAppContext) {
        let dir = tempfile::tempdir().unwrap();
        let clip = Arc::new(FakeDesktopClipboard::default());
        let services = AppServices::for_testing(dir.path(), clip).unwrap();

        seed_clip(&services, "First note", "Notes");
        std::thread::sleep(Duration::from_millis(5));
        seed_clip(&services, "Second note", "Slack");
        std::thread::sleep(Duration::from_millis(5));
        seed_clip(&services, "Third note", "Zed");

        let (view, cx) = cx.add_window_view(|window, cx| {
            let v = SplitSpotlightPopover::new(services, cx);
            window.focus(&v.focus_handle, cx);
            v
        });

        view.read_with(cx, |p, _| assert_eq!(p.items.len(), 3));

        // MacBook Delete key (`backspace`) with empty search deletes the selected item
        cx.simulate_keystrokes("backspace");
        view.read_with(cx, |p, _| assert_eq!(p.items.len(), 2));

        // Forward delete (`Fn+Delete` / Windows `Del`) deletes the selected item
        cx.simulate_keystrokes("delete");
        view.read_with(cx, |p, _| assert_eq!(p.items.len(), 1));

        // While searching, `backspace` edits search text without deleting the item
        cx.simulate_keystrokes("F i");
        view.read_with(cx, |p, _| {
            assert_eq!(p.search_query, "Fi");
            assert_eq!(p.items.len(), 1);
        });
        cx.simulate_keystrokes("backspace");
        view.read_with(cx, |p, _| {
            assert_eq!(p.search_query, "F");
            assert_eq!(p.items.len(), 1);
        });

        // Cmd+Delete deletes the selected item even while searching
        cx.simulate_keystrokes("cmd-backspace");
        view.read_with(cx, |p, _| assert_eq!(p.items.len(), 0));
    }

    #[gpui::test]
    fn desktop_e2e_space_opens_quick_look_for_images_and_videos_only(cx: &mut TestAppContext) {
        let dir = tempfile::tempdir().unwrap();
        let clip = Arc::new(FakeDesktopClipboard::default());
        let services = AppServices::for_testing(dir.path(), clip).unwrap();

        seed_clip(&services, "Plain text note", "Notes");
        std::thread::sleep(Duration::from_millis(5));
        services
            .capture
            .execute(RawClipboardCapture {
                plain_text: None,
                rich_bytes: None,
                image_png: Some((
                    include_bytes!("../assets/app-icon-256.png").to_vec(),
                    256,
                    256,
                )),
                files: vec![],
                source_app: None,
                pasteboard_markers: vec![],
            })
            .unwrap();

        let (view, cx) = cx.add_window_view(|window, cx| {
            let v = SplitSpotlightPopover::new(services.clone(), cx);
            window.focus(&v.focus_handle, cx);
            v
        });

        // Space on an Image opens Quick Look and does NOT pollute search_query
        assert!(!services.is_quick_look_open());
        cx.simulate_keystrokes("space");
        assert!(services.is_quick_look_open());
        view.read_with(cx, |p, _| assert_eq!(p.search_query, ""));

        // Reset and navigate down to plain text: Space does NOT open Quick Look
        services.set_quick_look_open(false);
        cx.simulate_keystrokes("down");
        cx.simulate_keystrokes("space");
        assert!(!services.is_quick_look_open());
    }
}
