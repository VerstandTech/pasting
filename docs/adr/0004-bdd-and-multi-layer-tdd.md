# ADR 0004: Persona-Driven BDD & Multi-Layer TDD Strategy (Desktop & Mobile)

## Status
Accepted

## Context
Pasting spans multiple surfaces (macOS GPUI desktop, a separate Rust/Axum + PostgreSQL + Cloudflare R2 sync server, and future iOS/Android mobile apps via UniFFI) while handling sensitive user clipboard data with client-side E2EE. Relying solely on ad-hoc unit tests risks UX regressions, focus/shortcut bugs, cross-device sync divergence, and platform behavioral drift between Desktop and Mobile.

## Decision
We adopt **Persona-Driven BDD + Strict Red/Green Multi-Layer TDD** across the entire monorepo:

1. **Persona-Driven BDD Specification (`docs/bdd/` + `tests/features/`):**
   - `docs/bdd/TARGET_PUBLIC.md` defines target personas (daily pains, constraints, dreams, fluency, and confusion risks) before authoring `.feature` files.
   - User-observable behaviors are specified in Gherkin under `tests/features/<domain>/*.feature` with closed tags: `@domain`, `@use-case`, `@desktop`, `@mobile`, `@sync`, `@e2e`, `@quarantine`.
   - Native Rust **`cucumber`** (`crates/pasting-bdd`) executes `.feature` files directly inside `cargo test --workspace`.

2. **Four-Layer TDD Pyramid:**
   - **Unit Tests (pure, zero I/O):** Domain invariants, HLC ordering, privacy policies, text classification, use cases with in-memory ports, icon/color math, and UI formatting/anchor helpers.
   - **Integration Tests:** Real SQLite + FTS5, `FsBlobStore`, `XChaCha20-Poly1305` + Argon2id/HKDF, live macOS `NSPasteboard`/`NSWorkspace` (opt-in `--ignored` suite), Axum + PostgreSQL (`sqlx::test`) + R2-compatible storage, and UniFFI Swift `XCTest` / Kotlin `JUnit`.
   - **Desktop UI & E2E Tests:** GPUI headless tests (`#[gpui::test]` + `gpui/test-support`) exercising `SplitSpotlightPopover` keyboard/mouse journeys over real local SQLite + fake OS clipboard, plus macOS binary smoke tests.
   - **Mobile E2E Tests (Phase 5):** Cross-platform **Maestro** flows (plus `XCUITest` / Jetpack Compose UI tests) validating `@mobile` Gherkin scenarios including real-time cross-device E2EE sync with Desktop.

3. **Workflow Rule:**
   - Retroactively cover Phases 0–3 in **Phase 3.5** before starting Phase 4.
   - For Phases 4 and 5, every new capability starts with persona-grounded Gherkin scenarios and red tests at the appropriate layers before implementation.

## Consequences
- Desktop and future Mobile clients share one living behavioral specification (`tests/features/`).
- Refactoring GPUI views, SQLite queries, or sync transport is safe because both domain contracts and full keyboard/sync journeys are continuously verified.
