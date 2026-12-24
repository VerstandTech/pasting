# ADR 0002: End-to-End Encrypted Sync & Cloudflare R2 Blob Storage

## Status
Accepted

## Context
Clipboard history routinely contains sensitive text, tokens, links, and screenshots. Users need fast multi-device sync across desktop and mobile without exposing plaintext clipboard contents to the sync backend.

## Decision
1. **Client-Side E2EE (`XChaCha20-Poly1305`):**
   - Every synced clipboard record payload and binary blob is encrypted on-device before leaving the client using `XChaCha20-Poly1305` with a fresh 24-byte random nonce and Associated Authenticated Data (AAD) bound to `(user_id, entity_id, schema_version)`.
   - Master key derivation uses **Argon2id** from the user's sync passphrase / recovery secret, expanded via **HKDF-SHA256** into domain-separated subkeys (`payload_key`, `blob_key`, `dedup_index_key`).
2. **Local-First Delta Sync:**
   - Local writes commit immediately to SQLite + an append-only `sync_outbox` table.
   - Records use `UUIDv7` IDs, Hybrid Logical Clocks (`HlcTimestamp`) for deterministic LWW conflict resolution, and `deleted_at` tombstones for cross-device deletion.
3. **Backend Stack (`apps/server`):**
   - **Axum** HTTP + WebSocket server backed by **PostgreSQL** (`sqlx`) for user/device metadata and the monotonic `sync_seq` delta log.
   - **Cloudflare R2** (S3-compatible API) for encrypted binary blobs (images, thumbnails, rich text, cached app icons) via short-lived presigned PUT/GET URLs, keeping Postgres lightweight and avoiding egress fees.

## Consequences
- Server compromise cannot reveal plaintext clipboard history or images.
- Offline edits and multi-device conflicts merge deterministically without data loss.
