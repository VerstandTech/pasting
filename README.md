# Pasting

A compact, native, end-to-end encrypted cross-device clipboard manager built in **Rust + GPUI**, structured as a **DDD + Clean Architecture** monorepo for desktop (macOS first) and future mobile apps.

## Architecture Overview

- **`crates/pasting-domain`** — Pure Rust domain model, value objects (`ItemId`, `ContentHash`, `HlcTimestamp`), aggregates (`ClipboardItem`, `Collection`), domain events, and port traits. Zero I/O or UI dependencies.
- **`crates/pasting-protocol`** — Versioned wire contracts (`v1`) for encrypted delta sync and Cloudflare R2 presigned blob transfers, shared between client and server.
- **`crates/pasting-application`** — Use cases (`CaptureClip`, `SearchHistory`, `PasteItem`, `ManageCollections`, `SyncEngine`), content classification, deduplication, and privacy filtering.
- **`crates/pasting-infra-local`** — Local adapters: SQLite + FTS5 repository, content-addressed filesystem blob store, and `XChaCha20-Poly1305` + Argon2id/HKDF E2EE crypto adapter.
- **`crates/pasting-platform-macos`** — macOS native adapters (`NSPasteboard`, `NSWorkspace` frontmost app icon extraction, `NSPanel`, global hotkey `⌘⇧V`).
- **`apps/desktop`** — GPUI desktop app implementing the Split Spotlight Popover anchored top-right beneath the menu bar tray icon.
- **`apps/server` + `crates/pasting-server-*`** — Independently deployable Axum sync backend backed by PostgreSQL (`sqlx`) and Cloudflare R2.

## Quick Commands

```bash
cargo check --workspace
cargo test --workspace
cargo clippy --workspace --all-targets
```
