# Pasting BDD & Gherkin Conventions

## 1. File Layout
- Personas & product truth: `docs/bdd/TARGET_PUBLIC.md`
- Feature files: `tests/features/<domain>/<capability>.feature`
  - `tests/features/capture/` — clipboard capture, classification, deduplication, privacy exclusions
  - `tests/features/history/` — FTS5 search, pinning, collections, pruning, tombstones, paste modes
  - `tests/features/sync/` — local-first outbox, `XChaCha20-Poly1305` E2EE, HLC conflict merge, tombstones
  - `tests/features/desktop/` — Split Spotlight Popover (Option B) keyboard & click flows
  - `tests/features/mobile/` — (Phase 5) iOS & Android cross-device flows

## 2. Closed Tag Set
Every scenario or feature uses only tags from this closed set:
- `@domain` — pure domain invariants & policies
- `@use-case` — application use cases over local SQLite + blob store
- `@desktop` — desktop popover UX behavior (headless GPUI + controller)
- `@mobile` — (Phase 5) mobile UniFFI + Maestro E2E scenarios
- `@sync` — multi-device E2EE sync scenarios
- `@e2e` — end-to-end journey spanning capture -> store -> UI/sync -> paste
- `@quarantine` — temporarily quarantined flaky scenario (requires linked issue)

## 3. Feature Header Rules
Every `.feature` file MUST open with:
```gherkin
# Personas: <ID Name (role/device)>, ...
# Confusion covered: <classes from TARGET_PUBLIC.md>
```
- Write user-observable outcomes, never internal method names or SQL details.
- Never assert unshipped capabilities (respect `TARGET_PUBLIC.md` §7 product-truth guardrails).
- Design primary recovery & empty-state paths for the lowest primary persona IQ (`P — Sofia`, IQ 2).

## 4. Running BDD & TDD Suites
```bash
# Run all unit, integration, GPUI headless E2E, and Cucumber BDD suites
cargo test --workspace

# Run only the native Rust Cucumber BDD suite
cargo test -p pasting-bdd --test bdd

# Run strict clippy across all targets
cargo clippy --workspace --all-targets -- -D warnings
```
