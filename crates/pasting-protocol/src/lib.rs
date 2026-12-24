//! Versioned client <-> server sync protocol (`v1`).
//!
//! Shared at compile time by `pasting-application` / `pasting-infra-local` and `apps/server`.

use chrono::{DateTime, Utc};
use pasting_domain::{BlobId, DeviceId, HlcTimestamp, OutboxEntityKind, OutboxOperation};
use serde::{Deserialize, Serialize};

pub const PROTOCOL_SCHEMA_VERSION: u16 = 1;

/// Client-side E2EE (`XChaCha20-Poly1305`) ciphertext wrapper.
///
/// The server treats `ciphertext` as opaque bytes and validates only envelope framing.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EncryptedEnvelope {
    pub schema_version: u16,
    pub key_id: String,
    pub nonce: [u8; 24],
    pub ciphertext: Vec<u8>,
}

/// Single encrypted entity mutation exchanged during delta push/pull.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SyncDeltaRecord {
    /// Monotonic sequence number assigned by the server (`0` on client push).
    pub sync_seq: u64,
    pub entity_kind: OutboxEntityKind,
    pub entity_id: String,
    pub operation: OutboxOperation,
    pub hlc: HlcTimestamp,
    pub envelope: EncryptedEnvelope,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PushDeltasRequest {
    pub device_id: DeviceId,
    pub deltas: Vec<SyncDeltaRecord>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PushDeltasResponse {
    pub accepted_count: usize,
    pub latest_sync_seq: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PullDeltasRequest {
    pub device_id: DeviceId,
    pub since_seq: u64,
    pub limit: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PullDeltasResponse {
    pub deltas: Vec<SyncDeltaRecord>,
    pub next_cursor: u64,
    pub has_more: bool,
}

/// Requests a short-lived Cloudflare R2 presigned URL for encrypted blob transfer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BlobTicketRequest {
    pub blob_id: BlobId,
    pub size_bytes: u64,
    pub direction: BlobTransferDirection,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BlobTransferDirection {
    Upload,
    Download,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BlobTicketResponse {
    pub blob_id: BlobId,
    pub presigned_url: String,
    pub expires_at: DateTime<Utc>,
    /// True when Cloudflare R2 already stores this content-addressed ciphertext blob.
    pub already_exists: bool,
}

/// Lightweight WebSocket wake-up signal pushed by `apps/server` when another device syncs.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "event", rename_all = "snake_case")]
pub enum SyncWakeupEvent {
    NewDeltas {
        latest_sync_seq: u64,
        origin_device_id: DeviceId,
    },
    Heartbeat {
        server_time: DateTime<Utc>,
    },
}

/// Builds deterministic AAD bytes bound to `(user_id, entity_id, schema_version)`.
pub fn build_envelope_aad(user_id: &str, entity_id: &str, schema_version: u16) -> Vec<u8> {
    format!("pasting:v{schema_version}:{user_id}:{entity_id}").into_bytes()
}
