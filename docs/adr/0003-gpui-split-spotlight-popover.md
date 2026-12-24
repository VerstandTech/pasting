# ADR 0003: GPUI Top-Right Split Spotlight Popover (Direction B)

## Status
Accepted

## Context
Unlike full-width bottom clipboard docks, Pasting should feel lightweight, fast, and non-intrusive on desktop while always rendering a rich preview of the selected item and displaying its source application icon.

## Decision
Adopt **Design Direction B — Split Spotlight Popover (Master-Detail)**:
- Compact `~620 × 420 px` floating translucent dark glass popover (`WindowKind::Floating` / macOS non-activating `NSPanel` with `WindowBackgroundAppearance::Blurred`) anchored top-right directly beneath the menu bar tray icon.
- Opens on global `⌘⇧V` with a smooth slide-down + fade animation (~160ms ease-out).
- Unified top bar: instant search input, collection tabs (`History`, `Useful Links`, `Commands`, custom pinboards), and live E2EE sync status icon.
- Right column (`~45%`): compact vertical history rail with source app icon, truncated title, relative timestamp, and `↑`/`↓` arrow navigation + `⌘1–9` quick paste.
- Left column (`~55%`): always-visible rich preview stage displaying app header badge + source device, content-specific renderer (syntax-highlighted code, link OG card, image preview, color swatch, plain text), metadata pills, and action bar (`↵ Paste`, `Plain Text`, `Pin`, `↑`/`↓`).

## Consequences
- Users see 5–6 recent items AND full readable previews simultaneously without covering the bottom of their IDE or browser.
- Maps cleanly to mobile later by collapsing the split panes into a list-to-detail sheet.
