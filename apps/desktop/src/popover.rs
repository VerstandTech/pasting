use std::sync::Arc;
use std::time::Duration;

use gpui::{
    Animation, AnimationExt as _, Context, FocusHandle, Focusable, Hsla, ImageSource, IntoElement,
    KeyDownEvent, ObjectFit, SharedString, Window, div, ease_out_quint, img, prelude::*, px, rgba,
};
use pasting_application::PasteMode;
use pasting_domain::{ClipPayload, ClipboardItem, ColorRgba, SourceApp};
#[cfg(not(test))]
use pasting_platform_macos::MacOsTray;

use crate::state::{
    AppServices, FilterTab, format_relative_long, format_relative_short, parse_hex_hsla,
};

pub const POPOVER_WIDTH: f32 = 640.0;
pub const POPOVER_HEIGHT: f32 = 436.0;

// Refined dark obsidian glass palette matching Design Direction B
const BG_SHELL: u32 = 0x1316_20EA;
const BG_SURFACE: u32 = 0x1A1E_2DF2;
const BG_CODE: u32 = 0x0F12_1AF7;
const BG_SELECTED: u32 = 0x2229_46FF;
const BG_PILL: u32 = 0x2025_36CC;
const BG_ACCENT: u32 = 0x5B63_F5FF;
const BG_ACCENT_HOVER: u32 = 0x6D75_FFFF;
const BORDER_SUBTLE: u32 = 0xFFFF_FF1A;
const BORDER_SELECTED: u32 = 0x6366_F1CC;
const TEXT_PRIMARY: u32 = 0xF1F3_F9FF;
const TEXT_SECONDARY: u32 = 0x9BA3_BCFF;
const TEXT_MUTED: u32 = 0x6B72_8AFF;
const SYNC_GREEN: u32 = 0x34D3_99FF;

/// Design Direction B — Split Spotlight Popover (Master-Detail) anchored top-right.
///
/// - Top unified bar: instant search, filter tabs, E2EE sync indicator
/// - Left pane (56%): always-visible rich preview stage + source app header + action bar
/// - Right pane (44%): compact vertical history rail with source app icons & `↑`/`↓` navigation
pub struct SplitSpotlightPopover {
    services: Arc<AppServices>,
    focus_handle: FocusHandle,
    search_query: String,
    active_tab: FilterTab,
    items: Vec<ClipboardItem>,
    selected_index: usize,
    open_generation: u64,
    status_toast: Option<String>,
}

impl SplitSpotlightPopover {
    pub fn new(services: Arc<AppServices>, cx: &mut Context<Self>) -> Self {
        let focus_handle = cx.focus_handle();
        let items = services
            .query_history("", FilterTab::History)
            .unwrap_or_default();

        Self {
            services,
            focus_handle,
            search_query: String::new(),
            active_tab: FilterTab::History,
            items,
            selected_index: 0,
            open_generation: 1,
            status_toast: None,
        }
    }

    /// Replays entrance drop-in animation and refreshes items whenever invoked via `⌘⇧V` or tray.
    pub fn on_reopen(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.open_generation = self.open_generation.saturating_add(1);
        self.status_toast = None;
        self.reload_items(cx);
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
        cx.notify();
    }

    fn set_tab(&mut self, tab: FilterTab, cx: &mut Context<Self>) {
        self.active_tab = tab;
        self.selected_index = 0;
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
        // Hide app first so macOS restores focus cleanly to the target app before Cmd+V runs
        #[cfg(not(test))]
        MacOsTray::hide_app_to_restore_focus();
        window.remove_window();
        if let Err(err) = self.services.paste_item(item_id, mode) {
            tracing::error!("paste item failed: {err}");
            self.status_toast = Some(format!("Paste failed: {err}"));
            cx.notify();
        }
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
            "backspace" => {
                if mods.platform {
                    self.search_query.clear();
                } else {
                    self.search_query.pop();
                }
                self.selected_index = 0;
                self.reload_items(cx);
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

    fn render_top_bar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let query_display: SharedString = if self.search_query.is_empty() {
            "Search history...".into()
        } else {
            self.search_query.clone().into()
        };
        let query_color = if self.search_query.is_empty() {
            rgba(TEXT_MUTED)
        } else {
            rgba(TEXT_PRIMARY)
        };

        div()
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .gap_3()
            .px_4()
            .h(px(46.0))
            .border_b_1()
            .border_color(rgba(BORDER_SUBTLE))
            .child(
                // Left: Search prompt
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap_2()
                    .min_w(px(165.0))
                    .child(div().text_sm().text_color(rgba(TEXT_MUTED)).child("⌕"))
                    .child(
                        div()
                            .text_sm()
                            .text_color(query_color)
                            .truncate()
                            .max_w(px(155.0))
                            .child(query_display),
                    ),
            )
            .child(
                // Center: Compact filter pills
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap_1()
                    .children(FilterTab::ALL.into_iter().map(|tab| {
                        let active = self.active_tab == tab;
                        div()
                            .id(SharedString::from(format!("tab-{}", tab.label())))
                            .px_2p5()
                            .py_1()
                            .rounded_md()
                            .text_xs()
                            .cursor_pointer()
                            .bg(if active {
                                rgba(0x2B32_4DFF)
                            } else {
                                rgba(0x0000_0000)
                            })
                            .text_color(if active {
                                rgba(TEXT_PRIMARY)
                            } else {
                                rgba(TEXT_SECONDARY)
                            })
                            .hover(|s| s.bg(rgba(0x2329_40AA)))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.set_tab(tab, cx);
                            }))
                            .child(tab.label())
                    })),
            )
            .child(
                // Right: E2EE Sync status dot
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap_1p5()
                    .px_2()
                    .py_1()
                    .rounded_full()
                    .bg(rgba(0x1629_26CC))
                    .border_1()
                    .border_color(rgba(0x34D3_9933))
                    .child(div().size(px(6.0)).rounded_full().bg(rgba(SYNC_GREEN)))
                    .child(
                        div()
                            .text_xs()
                            .text_color(rgba(0xA7F3_D0FF))
                            .child("E2EE"),
                    ),
            )
    }

    fn render_source_icon(&self, source_app: Option<&SourceApp>, size_px: f32) -> impl IntoElement {
        if let Some(app) = source_app
            && let Some(blob_id) = app.icon_blob_id.as_ref()
            && let Some(image) = self.services.load_png_image(blob_id)
        {
            return div()
                .size(px(size_px))
                .rounded_md()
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
            .and_then(|hex| parse_hex_hsla(hex, 0xCC))
            .unwrap_or_else(|| rgba(0x4F56_E5CC).into());

        div()
            .size(px(size_px))
            .rounded_md()
            .bg(badge_bg)
            .flex()
            .items_center()
            .justify_center()
            .flex_shrink_0()
            .text_xs()
            .text_color(rgba(TEXT_PRIMARY))
            .child(initial)
            .into_any_element()
    }

    #[allow(clippy::too_many_lines)]
    fn render_preview_pane(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(item) = self.selected_item() else {
            return div()
                .flex_1()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap_2()
                .p_6()
                .child(
                    div()
                        .text_sm()
                        .text_color(rgba(TEXT_PRIMARY))
                        .child("Clipboard history is empty"),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(rgba(TEXT_MUTED))
                        .child("Press ⌘C anywhere — items appear here automatically."),
                )
                .into_any_element();
        };

        let accent_strip: Hsla = item
            .source_app
            .as_ref()
            .and_then(|app| app.accent_hex.as_deref())
            .and_then(|hex| parse_hex_hsla(hex, 0x30))
            .unwrap_or_else(|| rgba(0x3B46_7540).into());

        let app_name = item
            .source_app
            .as_ref()
            .map_or("Unknown App", |a| a.display_name.as_str());
        let subtitle = format!("{app_name} · {}", item.origin_device_name);
        let time_long = format_relative_long(item.updated_at);
        let is_pinned = item.is_pinned;

        let metadata_pills = build_metadata_pills(item);

        div()
            .w(px(POPOVER_WIDTH * 0.56))
            .h_full()
            .flex()
            .flex_col()
            .justify_between()
            .p_3()
            .gap_2p5()
            .child(
                // Top: Source app tinted header card
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .px_3()
                    .py_2()
                    .rounded_lg()
                    .bg(accent_strip)
                    .border_1()
                    .border_color(rgba(BORDER_SUBTLE))
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap_2p5()
                            .child(self.render_source_icon(item.source_app.as_ref(), 26.0))
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(rgba(TEXT_PRIMARY))
                                            .child(item.kind().label()),
                                    )
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(rgba(TEXT_SECONDARY))
                                            .child(subtitle),
                                    ),
                            ),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(rgba(TEXT_SECONDARY))
                            .child(time_long),
                    ),
            )
            .child(
                // Center: Always-visible rich preview surface
                self.render_payload_preview(&item.payload),
            )
            .child(
                // Bottom: Metadata pills + Action footer
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .flex_wrap()
                            .gap_1p5()
                            .children(metadata_pills.into_iter().map(|pill| {
                                div()
                                    .px_2()
                                    .py_0p5()
                                    .rounded_md()
                                    .bg(rgba(BG_PILL))
                                    .border_1()
                                    .border_color(rgba(BORDER_SUBTLE))
                                    .text_xs()
                                    .text_color(rgba(TEXT_SECONDARY))
                                    .child(pill)
                            })),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .pt_1()
                            .border_t_1()
                            .border_color(rgba(BORDER_SUBTLE))
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .gap_1p5()
                                    .child(
                                        div()
                                            .id("btn-paste")
                                            .px_3()
                                            .py_1()
                                            .rounded_md()
                                            .bg(rgba(BG_ACCENT))
                                            .hover(|s| s.bg(rgba(BG_ACCENT_HOVER)))
                                            .cursor_pointer()
                                            .text_xs()
                                            .text_color(rgba(TEXT_PRIMARY))
                                            .on_click(cx.listener(|this, _, window, cx| {
                                                this.paste_selected(
                                                    PasteMode::Original,
                                                    window,
                                                    cx,
                                                );
                                            }))
                                            .child("↵ Paste"),
                                    )
                                    .child(
                                        div()
                                            .id("btn-plain")
                                            .px_2p5()
                                            .py_1()
                                            .rounded_md()
                                            .bg(rgba(BG_PILL))
                                            .border_1()
                                            .border_color(rgba(BORDER_SUBTLE))
                                            .hover(|s| s.bg(rgba(0x2B32_48FF)))
                                            .cursor_pointer()
                                            .text_xs()
                                            .text_color(rgba(TEXT_SECONDARY))
                                            .on_click(cx.listener(|this, _, window, cx| {
                                                this.paste_selected(
                                                    PasteMode::PlainTextOnly,
                                                    window,
                                                    cx,
                                                );
                                            }))
                                            .child("Plain Text"),
                                    )
                                    .child(
                                        div()
                                            .id("btn-pin")
                                            .px_2()
                                            .py_1()
                                            .rounded_md()
                                            .bg(if is_pinned {
                                                rgba(0x3B2F_66CC)
                                            } else {
                                                rgba(BG_PILL)
                                            })
                                            .border_1()
                                            .border_color(rgba(BORDER_SUBTLE))
                                            .hover(|s| s.bg(rgba(0x2B32_48FF)))
                                            .cursor_pointer()
                                            .text_xs()
                                            .text_color(if is_pinned {
                                                rgba(0xC4B5_FDFF)
                                            } else {
                                                rgba(TEXT_SECONDARY)
                                            })
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.toggle_pin_selected(cx);
                                            }))
                                            .child(if is_pinned { "★ Pinned" } else { "☆ Pin" }),
                                    )
                                    .child(
                                        div()
                                            .id("btn-delete")
                                            .px_2()
                                            .py_1()
                                            .rounded_md()
                                            .bg(rgba(BG_PILL))
                                            .border_1()
                                            .border_color(rgba(BORDER_SUBTLE))
                                            .hover(|s| s.bg(rgba(0x4C1D_24CC)))
                                            .cursor_pointer()
                                            .text_xs()
                                            .text_color(rgba(TEXT_MUTED))
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.delete_selected(cx);
                                            }))
                                            .child("⌫"),
                                    ),
                            )
                            .child(
                                // Tactile up/down arrow buttons matching Option B
                                div()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .gap_1()
                                    .child(
                                        div()
                                            .id("btn-arrow-up")
                                            .size(px(24.0))
                                            .rounded_md()
                                            .bg(rgba(BG_PILL))
                                            .border_1()
                                            .border_color(rgba(BORDER_SUBTLE))
                                            .hover(|s| s.bg(rgba(0x2B32_48FF)))
                                            .cursor_pointer()
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .text_xs()
                                            .text_color(rgba(TEXT_SECONDARY))
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.move_selection(-1, cx);
                                            }))
                                            .child("↑"),
                                    )
                                    .child(
                                        div()
                                            .id("btn-arrow-down")
                                            .size(px(24.0))
                                            .rounded_md()
                                            .bg(rgba(BG_PILL))
                                            .border_1()
                                            .border_color(rgba(BORDER_SUBTLE))
                                            .hover(|s| s.bg(rgba(0x2B32_48FF)))
                                            .cursor_pointer()
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .text_xs()
                                            .text_color(rgba(TEXT_SECONDARY))
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.move_selection(1, cx);
                                            }))
                                            .child("↓"),
                                    ),
                            ),
                    ),
            )
            .into_any_element()
    }

    #[allow(clippy::too_many_lines)]
    fn render_payload_preview(&self, payload: &ClipPayload) -> impl IntoElement {
        match payload {
            ClipPayload::Code { text, .. } => {
                let preview: String = text.chars().take(1_200).collect();
                div()
                    .id("preview-scroll-code")
                    .flex_1()
                    .overflow_y_scroll()
                    .p_3()
                    .rounded_lg()
                    .bg(rgba(BG_CODE))
                    .border_1()
                    .border_color(rgba(BORDER_SUBTLE))
                    .font_family("Menlo")
                    .text_xs()
                    .text_color(rgba(0xC7D2_FEFF))
                    .child(preview)
                    .into_any_element()
            }
            ClipPayload::Color { raw, rgba: color } => {
                let swatch = color_rgba_to_gpui(*color);
                div()
                    .flex_1()
                    .flex()
                    .flex_col()
                    .items_center()
                    .justify_center()
                    .gap_3()
                    .p_4()
                    .rounded_lg()
                    .bg(rgba(BG_CODE))
                    .border_1()
                    .border_color(rgba(BORDER_SUBTLE))
                    .child(
                        div()
                            .w(px(160.0))
                            .h(px(96.0))
                            .rounded_xl()
                            .bg(swatch)
                            .border_1()
                            .border_color(rgba(0xFFFF_FF33))
                            .shadow_md(),
                    )
                    .child(
                        div()
                            .font_family("Menlo")
                            .text_sm()
                            .text_color(rgba(TEXT_PRIMARY))
                            .child(format!("{} · rgb({}, {}, {})", color.to_hex(), color.r, color.g, color.b)),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(rgba(TEXT_MUTED))
                            .child(format!("Copied raw: {raw}")),
                    )
                    .into_any_element()
            }
            ClipPayload::Link {
                url,
                title,
                description,
                ..
            } => {
                let domain = url
                    .strip_prefix("https://")
                    .or_else(|| url.strip_prefix("http://"))
                    .unwrap_or(url)
                    .split('/')
                    .next()
                    .unwrap_or(url)
                    .to_string();

                div()
                    .flex_1()
                    .flex()
                    .flex_col()
                    .justify_center()
                    .gap_2()
                    .p_4()
                    .rounded_lg()
                    .bg(rgba(BG_CODE))
                    .border_1()
                    .border_color(rgba(BORDER_SUBTLE))
                    .child(
                        div()
                            .px_2()
                            .py_0p5()
                            .rounded_md()
                            .bg(rgba(0x1E3A_8A66))
                            .self_start()
                            .text_xs()
                            .text_color(rgba(0x93C5_FDFF))
                            .child(domain),
                    )
                    .child(
                        div()
                            .text_sm()
                            .text_color(rgba(TEXT_PRIMARY))
                            .child(title.clone().unwrap_or_else(|| url.clone())),
                    )
                    .when_some(description.clone(), |el, desc| {
                        el.child(div().text_xs().text_color(rgba(TEXT_SECONDARY)).child(desc))
                    })
                    .child(
                        div()
                            .font_family("Menlo")
                            .text_xs()
                            .text_color(rgba(TEXT_MUTED))
                            .child(url.clone()),
                    )
                    .into_any_element()
            }
            ClipPayload::Image {
                blob_id,
                width,
                height,
                ..
            } => {
                let maybe_img = self.services.load_png_image(blob_id);
                div()
                    .flex_1()
                    .flex()
                    .items_center()
                    .justify_center()
                    .p_2()
                    .rounded_lg()
                    .bg(rgba(BG_CODE))
                    .border_1()
                    .border_color(rgba(BORDER_SUBTLE))
                    .overflow_hidden()
                    .child(if let Some(image) = maybe_img {
                        img(ImageSource::Image(image))
                            .max_w_full()
                            .max_h(px(195.0))
                            .object_fit(ObjectFit::Contain)
                            .rounded_md()
                            .into_any_element()
                    } else {
                        div()
                            .text_xs()
                            .text_color(rgba(TEXT_MUTED))
                            .child(format!("Image {width}×{height} (blob unavailable)"))
                            .into_any_element()
                    })
                    .into_any_element()
            }
            ClipPayload::Files { entries } => div()
                .id("preview-scroll-files")
                .flex_1()
                .overflow_y_scroll()
                .flex()
                .flex_col()
                .gap_1p5()
                .p_3()
                .rounded_lg()
                .bg(rgba(BG_CODE))
                .border_1()
                .border_color(rgba(BORDER_SUBTLE))
                .children(entries.iter().map(|entry| {
                    div()
                        .flex()
                        .flex_col()
                        .px_2p5()
                        .py_1p5()
                        .rounded_md()
                        .bg(rgba(BG_SURFACE))
                        .child(
                            div()
                                .text_xs()
                                .text_color(rgba(TEXT_PRIMARY))
                                .child(entry.name.clone()),
                        )
                        .child(
                            div()
                                .font_family("Menlo")
                                .text_xs()
                                .text_color(rgba(TEXT_MUTED))
                                .truncate()
                                .child(entry.path.clone()),
                        )
                }))
                .into_any_element(),
            ClipPayload::PlainText { text, .. } | ClipPayload::RichText { plain_text: text, .. } => {
                let preview: String = text.chars().take(1_400).collect();
                div()
                    .id("preview-scroll-text")
                    .flex_1()
                    .overflow_y_scroll()
                    .p_3()
                    .rounded_lg()
                    .bg(rgba(BG_CODE))
                    .border_1()
                    .border_color(rgba(BORDER_SUBTLE))
                    .text_xs()
                    .text_color(rgba(TEXT_PRIMARY))
                    .child(preview)
                    .into_any_element()
            }
        }
    }

    #[allow(clippy::too_many_lines)]
    fn render_history_rail(&self, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .id("history-rail-scroll")
            .flex_1()
            .h_full()
            .overflow_y_scroll()
            .border_l_1()
            .border_color(rgba(BORDER_SUBTLE))
            .p_2()
            .flex()
            .flex_col()
            .gap_1()
            .children(self.items.iter().enumerate().map(|(idx, item)| {
                let selected = idx == self.selected_index;
                let item_id = item.id;
                let title = item.payload.preview_title();
                let time_short = format_relative_short(item.updated_at);
                let swatch = match &item.payload {
                    ClipPayload::Color { rgba: c, .. } => Some(color_rgba_to_gpui(*c)),
                    _ => None,
                };
                let shortcut_badge = (idx < 9).then(|| format!("⌘{}", idx + 1));

                div()
                    .id(SharedString::from(format!("clip-row-{}", item.id)))
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .px_2p5()
                    .py_2()
                    .rounded_lg()
                    .cursor_pointer()
                    .bg(if selected {
                        rgba(BG_SELECTED)
                    } else {
                        rgba(0x0000_0000)
                    })
                    .border_1()
                    .border_color(if selected {
                        rgba(BORDER_SELECTED)
                    } else {
                        rgba(0x0000_0000)
                    })
                    .hover(|s| {
                        s.bg(if selected {
                            rgba(BG_SELECTED)
                        } else {
                            rgba(0x1D22_36AA)
                        })
                    })
                    .on_click(cx.listener(move |this, event: &gpui::ClickEvent, window, cx| {
                        this.selected_index = idx;
                        if event.click_count() >= 2 {
                            this.paste_item_by_id(item_id, PasteMode::Original, window, cx);
                        } else {
                            cx.notify();
                        }
                    }))
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap_2()
                            .min_w_0()
                            .flex_1()
                            .child(self.render_source_icon(item.source_app.as_ref(), 20.0))
                            .when_some(swatch, |el, swatch_color| {
                                el.child(
                                    div()
                                        .size(px(12.0))
                                        .rounded_sm()
                                        .bg(swatch_color)
                                        .border_1()
                                        .border_color(rgba(0xFFFF_FF33))
                                        .flex_shrink_0(),
                                )
                            })
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(if selected {
                                        rgba(TEXT_PRIMARY)
                                    } else {
                                        rgba(0xD3D8_E8FF)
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
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap_1p5()
                            .flex_shrink_0()
                            .when(selected && shortcut_badge.is_some(), |el| {
                                el.child(
                                    div()
                                        .px_1()
                                        .rounded_sm()
                                        .bg(rgba(0x313A_62FF))
                                        .text_xs()
                                        .text_color(rgba(0xA5B4_FCFF))
                                        .child(shortcut_badge.unwrap_or_default()),
                                )
                            })
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(rgba(TEXT_MUTED))
                                    .child(time_short),
                            ),
                    )
            }))
    }
}

impl Focusable for SplitSpotlightPopover {
    fn focus_handle(&self, _cx: &gpui::App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for SplitSpotlightPopover {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let anim_id = SharedString::from(format!("popover-enter-{}", self.open_generation));

        div()
            .id("pasting-popover-root")
            .track_focus(&self.focus_handle)
            .on_key_down(cx.listener(Self::handle_key_down))
            .size_full()
            .flex()
            .flex_col()
            .rounded(px(16.0))
            .bg(rgba(BG_SHELL))
            .border_1()
            .border_color(rgba(BORDER_SUBTLE))
            .shadow_lg()
            .overflow_hidden()
            .child(self.render_top_bar(cx))
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .flex_row()
                    .child(self.render_preview_pane(cx))
                    .child(self.render_history_rail(cx)),
            )
            .with_animation(
                anim_id,
                Animation::new(Duration::from_millis(180)).with_easing(ease_out_quint()),
                |el, delta| {
                    let y_offset = (1.0 - delta) * -8.0;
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

fn build_metadata_pills(item: &ClipboardItem) -> Vec<String> {
    let mut pills = Vec::new();
    match &item.payload {
        ClipPayload::PlainText {
            char_count,
            line_count,
            ..
        } => {
            pills.push(format!("{char_count} chars"));
            pills.push(format!("{line_count} lines"));
        }
        ClipPayload::Code {
            char_count,
            line_count,
            language,
            ..
        } => {
            pills.push(format!("{char_count} chars"));
            pills.push(format!("{line_count} lines"));
            if let Some(lang) = language {
                pills.push(lang.clone());
            }
        }
        ClipPayload::RichText { format, .. } => {
            pills.push(format.to_ascii_uppercase());
        }
        ClipPayload::Link { .. } => {
            pills.push("URL".into());
        }
        ClipPayload::Color { rgba: c, .. } => {
            pills.push(c.to_hex());
        }
        ClipPayload::Image {
            width,
            height,
            size_bytes,
            ..
        } => {
            pills.push(format!("{width}×{height}"));
            pills.push(format!("{} KB", (*size_bytes / 1024).max(1)));
        }
        ClipPayload::Files { entries } => {
            pills.push(format!("{} file(s)", entries.len()));
        }
    }
    pills.push("Local".into());
    pills
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use gpui::TestAppContext;
    use pasting_domain::ports::ClipboardSource;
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
                    accent_hex: Some("#6366F1".into()),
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
        seed_clip(&services, "#6366F1", "Figma");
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

        // First Escape clears search query without closing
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

        // Pin currently selected item via Cmd+P then Tab to Pinned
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
}
