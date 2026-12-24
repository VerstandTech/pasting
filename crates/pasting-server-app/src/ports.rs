use async_trait::async_trait;
use chrono::{DateTime, Utc};
use pasting_domain::{BlobId, DeviceId};
use pasting_protocol::{SyncDeltaRecord, SyncWakeupEvent};

use crate::error::ServerResult;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AuthenticatedDevice {
    pub user_id: String,
    pub device_id: DeviceId,
}

#[async_trait]
pub trait UserDeviceRepository: Send + Sync {
    async fn upsert_user_and_device(
        &self,
        email: &str,
        device_id: &DeviceId,
        device_name: &str,
        platform: &str,
    ) -> ServerResult<String>;

    async fn device_belongs_to_user(
        &self,
        user_id: &str,
        device_id: &DeviceId,
    ) -> ServerResult<bool>;
}

#[async_trait]
pub trait DeltaLogRepository: Send + Sync {
    /// Appends encrypted deltas for `user_id`, assigning strictly monotonic per-user `sync_seq`,
    /// and returns the new highest `sync_seq`.
    async fn append_deltas(
        &self,
        user_id: &str,
        deltas: Vec<SyncDeltaRecord>,
    ) -> ServerResult<u64>;

    /// Returns `(deltas, next_cursor, has_more)` strictly scoped to `user_id`.
    async fn pull_deltas_since(
        &self,
        user_id: &str,
        since_seq: u64,
        limit: usize,
    ) -> ServerResult<(Vec<SyncDeltaRecord>, u64, bool)>;
}

#[async_trait]
pub trait BlobRegistryRepository: Send + Sync {
    async fn blob_exists(&self, user_id: &str, blob_id: &BlobId) -> ServerResult<bool>;
    async fn record_blob(
        &self,
        user_id: &str,
        blob_id: &BlobId,
        size_bytes: u64,
    ) -> ServerResult<()>;
}

pub trait ObjectPresigner: Send + Sync {
    fn presign_put(
        &self,
        object_key: &str,
        expires_secs: u64,
    ) -> ServerResult<(String, DateTime<Utc>)>;

    fn presign_get(
        &self,
        object_key: &str,
        expires_secs: u64,
    ) -> ServerResult<(String, DateTime<Utc>)>;
}

pub trait TokenService: Send + Sync {
    fn issue(&self, user_id: &str, device_id: &DeviceId) -> ServerResult<String>;
    fn verify(&self, token: &str) -> ServerResult<AuthenticatedDevice>;
}

pub trait WakeupPublisher: Send + Sync {
    fn publish(&self, user_id: &str, event: SyncWakeupEvent);
}
