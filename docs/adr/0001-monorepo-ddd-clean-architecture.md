# ADR 0001: Monorepo with DDD & Clean Architecture

## Status
Accepted

## Context
Pasting targets macOS desktop first (Rust + GPUI), a separate self-hosted backend sync server, and future mobile clients (iOS / Android) sharing the same clipboard business rules, deduplication, local-first database, and E2EE sync engine.

## Decision
We organize Pasting as a single Cargo workspace enforcing strict inward dependencies:
1. `pasting-domain` has zero I/O, zero async runtime, and zero platform/UI dependencies. All persistence, encryption, sync transport, and OS hooks are defined as port traits in `pasting-domain::ports`.
2. `pasting-application` implements use cases depending strictly on `pasting-domain` (and `pasting-protocol` for sync orchestration).
3. `pasting-infra-local` and `pasting-platform-*` implement domain ports for local SQLite/FTS5, filesystem blobs, E2EE cryptography, and OS APIs.
4. `apps/server`, `pasting-server-app`, and `pasting-server-infra` live in separate workspace crates so the backend builds and deploys independently while sharing `pasting-protocol` at compile time.
5. Future mobile apps will bind `pasting-application` + `pasting-infra-local` through a dedicated `pasting-ffi` (UniFFI) crate without duplicating business logic.

## Consequences
- Domain and application logic run deterministically in sub-second unit tests.
- Replacing SQLite, swapping GPUI views, or adding Windows/Linux/iOS/Android requires zero changes to core rules.
