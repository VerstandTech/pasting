use std::collections::{HashMap, HashSet};
use std::sync::Mutex;

use async_trait::async_trait;
use pasting_domain::{BlobId, DeviceId};
use pasting_protocol::SyncDeltaRecord;
use pasting_server_app::{
    BlobRegistryRepository, DeltaLogRepository, ServerResult, UserDeviceRepository,
};
use uuid::Uuid;

/// Fast, thread-safe in-memory store for integration/BDD tests and local dev mode.
#[derive(Default)]
pub struct InMemoryServerStore {
    users_by_email: Mutex<HashMap<String, String>>,
    devices: Mutex<HashSet<(String, String)>>,
    deltas_by_user: Mutex<HashMap<String, Vec<SyncDeltaRecord>>>,
    blobs_by_user: Mutex<HashSet<(String, String)>>,
}

impl InMemoryServerStore {
    pub fn new() -> Self {
        Self::default()
    }
}

#[async_trait]
impl UserDeviceRepository for InMemoryServerStore {
    async fn upsert_user_and_device(
        &self,
        email: &str,
        device_id: &DeviceId,
        _device_name: &str,
        _platform: &str,
    ) -> ServerResult<String> {
        let user_id = self
            .users_by_email
            .lock()
            .expect("users mutex poisoned")
            .entry(email.to_string())
            .or_insert_with(|| Uuid::now_v7().to_string())
            .clone();

        self.devices
            .lock()
            .expect("devices mutex poisoned")
            .insert((user_id.clone(), device_id.as_str().to_string()));

        Ok(user_id)
    }

    async fn device_belongs_to_user(
        &self,
        user_id: &str,
        device_id: &DeviceId,
    ) -> ServerResult<bool> {
        Ok(self
            .devices
            .lock()
            .expect("devices mutex poisoned")
            .contains(&(user_id.to_string(), device_id.as_str().to_string())))
    }
}

#[async_trait]
impl DeltaLogRepository for InMemoryServerStore {
    async fn append_deltas(
        &self,
        user_id: &str,
        deltas: Vec<SyncDeltaRecord>,
    ) -> ServerResult<u64> {
        let mut logs = self.deltas_by_user.lock().expect("deltas mutex poisoned");
        let log = logs.entry(user_id.to_string()).or_default();
        for mut delta in deltas {
            let next_seq = (log.len() as u64) + 1;
            delta.sync_seq = next_seq;
            log.push(delta);
        }
        Ok(log.len() as u64)
    }

    async fn pull_deltas_since(
        &self,
        user_id: &str,
        since_seq: u64,
        limit: usize,
    ) -> ServerResult<(Vec<SyncDeltaRecord>, u64, bool)> {
        let logs = self.deltas_by_user.lock().expect("deltas mutex poisoned");
        let Some(log) = logs.get(user_id) else {
            return Ok((vec![], since_seq, false));
        };

        let matched: Vec<SyncDeltaRecord> = log
            .iter()
            .filter(|d| d.sync_seq > since_seq)
            .take(limit)
            .cloned()
            .collect();
        let next_cursor = matched.last().map_or(since_seq, |last| last.sync_seq);
        let has_more = (log.len() as u64) > next_cursor;

        Ok((matched, next_cursor, has_more))
    }
}

#[async_trait]
impl BlobRegistryRepository for InMemoryServerStore {
    async fn blob_exists(&self, user_id: &str, blob_id: &BlobId) -> ServerResult<bool> {
        Ok(self
            .blobs_by_user
            .lock()
            .expect("blobs mutex poisoned")
            .contains(&(user_id.to_string(), blob_id.as_str().to_string())))
    }

    async fn record_blob(
        &self,
        user_id: &str,
        blob_id: &BlobId,
        _size_bytes: u64,
    ) -> ServerResult<()> {
        self.blobs_by_user
            .lock()
            .expect("blobs mutex poisoned")
            .insert((user_id.to_string(), blob_id.as_str().to_string()));
        Ok(())
    }
}
