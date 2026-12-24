use std::sync::Arc;

use pasting_domain::ports::{
    CollectionRepository, CryptoEnvelope, ItemRepository, OutboxRepository,
};
use pasting_domain::{
    ClipboardItem, Collection, CollectionId, DeviceId, DomainError, DomainResult, ItemId,
    OutboxEntityKind, SyncCursor,
};
use pasting_protocol::{
    EncryptedEnvelope, PROTOCOL_SCHEMA_VERSION, PullDeltasRequest, PullDeltasResponse,
    PushDeltasRequest, PushDeltasResponse, SyncDeltaRecord, build_envelope_aad,
};

/// Network transport port connecting the local sync engine to `apps/server`.
pub trait SyncTransport: Send + Sync {
    fn push_deltas(&self, req: PushDeltasRequest) -> DomainResult<PushDeltasResponse>;
    fn pull_deltas(&self, req: PullDeltasRequest) -> DomainResult<PullDeltasResponse>;
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SyncReport {
    pub pushed: usize,
    pub pulled: usize,
    pub merged: usize,
    pub cursor: SyncCursor,
}

/// Orchestrates local-first E2EE delta push + pull using `XChaCha20-Poly1305` envelopes
/// and HLC-based LWW merging.
pub struct SyncService {
    user_id: String,
    device_id: DeviceId,
    items: Arc<dyn ItemRepository>,
    collections: Arc<dyn CollectionRepository>,
    outbox: Arc<dyn OutboxRepository>,
    crypto: Arc<dyn CryptoEnvelope>,
    transport: Arc<dyn SyncTransport>,
}

impl SyncService {
    pub fn new(
        user_id: impl Into<String>,
        device_id: DeviceId,
        items: Arc<dyn ItemRepository>,
        collections: Arc<dyn CollectionRepository>,
        outbox: Arc<dyn OutboxRepository>,
        crypto: Arc<dyn CryptoEnvelope>,
        transport: Arc<dyn SyncTransport>,
    ) -> Self {
        Self {
            user_id: user_id.into(),
            device_id,
            items,
            collections,
            outbox,
            crypto,
            transport,
        }
    }

    pub fn sync_once(&self, batch_size: usize) -> DomainResult<SyncReport> {
        let pushed = self.push_pending(batch_size)?;
        let (pulled, merged, cursor) = self.pull_updates(batch_size)?;
        Ok(SyncReport {
            pushed,
            pulled,
            merged,
            cursor,
        })
    }

    fn push_pending(&self, batch_size: usize) -> DomainResult<usize> {
        let entries = self.outbox.pending(batch_size)?;
        if entries.is_empty() {
            return Ok(0);
        }

        let mut ids = Vec::with_capacity(entries.len());
        let mut deltas = Vec::with_capacity(entries.len());

        for entry in entries {
            let aad = build_envelope_aad(&self.user_id, &entry.entity_id, PROTOCOL_SCHEMA_VERSION);
            let (nonce, ciphertext) = self.crypto.encrypt(entry.payload_json.as_bytes(), &aad)?;
            ids.push(entry.id);
            deltas.push(SyncDeltaRecord {
                sync_seq: 0,
                entity_kind: entry.entity_kind,
                entity_id: entry.entity_id,
                operation: entry.operation,
                hlc: entry.hlc,
                envelope: EncryptedEnvelope {
                    schema_version: PROTOCOL_SCHEMA_VERSION,
                    key_id: self.crypto.key_id().to_string(),
                    nonce,
                    ciphertext,
                },
                created_at: entry.created_at,
            });
        }

        let resp = self.transport.push_deltas(PushDeltasRequest {
            device_id: self.device_id.clone(),
            deltas,
        })?;

        self.outbox.mark_acked(&ids)?;
        Ok(resp.accepted_count)
    }

    fn pull_updates(&self, batch_size: usize) -> DomainResult<(usize, usize, SyncCursor)> {
        let mut cursor = self.outbox.get_sync_cursor()?;
        let mut total_pulled = 0usize;
        let mut total_merged = 0usize;

        loop {
            let resp = self.transport.pull_deltas(PullDeltasRequest {
                device_id: self.device_id.clone(),
                since_seq: cursor.0,
                limit: batch_size,
            })?;

            total_pulled += resp.deltas.len();

            for delta in resp.deltas {
                let aad = build_envelope_aad(
                    &self.user_id,
                    &delta.entity_id,
                    delta.envelope.schema_version,
                );
                let plaintext =
                    self.crypto
                        .decrypt(&delta.envelope.nonce, &delta.envelope.ciphertext, &aad)?;

                match delta.entity_kind {
                    OutboxEntityKind::ClipboardItem => {
                        let remote: ClipboardItem =
                            serde_json::from_slice(&plaintext).map_err(|err| {
                                DomainError::Sync(format!("invalid item delta JSON: {err}"))
                            })?;
                        let item_id = ItemId::parse(&delta.entity_id)?;
                        if let Some(mut local) = self.items.find_by_id(item_id)? {
                            if local.merge_remote(remote) {
                                self.items.save(&local)?;
                                total_merged += 1;
                            }
                        } else {
                            self.items.save(&remote)?;
                            total_merged += 1;
                        }
                    }
                    OutboxEntityKind::Collection => {
                        let remote: Collection =
                            serde_json::from_slice(&plaintext).map_err(|err| {
                                DomainError::Sync(format!("invalid collection delta JSON: {err}"))
                            })?;
                        let col_id = CollectionId::parse(&delta.entity_id)?;
                        if let Some(local) = self.collections.find_by_id(col_id)? {
                            if remote.hlc > local.hlc {
                                self.collections.save(&remote)?;
                                total_merged += 1;
                            }
                        } else {
                            self.collections.save(&remote)?;
                            total_merged += 1;
                        }
                    }
                }
            }

            if resp.next_cursor > cursor.0 {
                cursor = SyncCursor(resp.next_cursor);
                self.outbox.set_sync_cursor(cursor)?;
            }

            if !resp.has_more {
                break;
            }
        }

        Ok((total_pulled, total_merged, cursor))
    }
}
