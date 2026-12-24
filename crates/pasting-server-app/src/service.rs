use std::sync::Arc;

use pasting_protocol::{
    BlobTicketRequest, BlobTicketResponse, BlobTransferDirection, PullDeltasRequest,
    PullDeltasResponse, PushDeltasRequest, PushDeltasResponse, RegisterDeviceRequest,
    RegisterDeviceResponse, SyncWakeupEvent,
};

use crate::error::{ServerError, ServerResult};
use crate::ports::{
    AuthenticatedDevice, BlobRegistryRepository, DeltaLogRepository, ObjectPresigner, TokenService,
    UserDeviceRepository, WakeupPublisher,
};

pub const MAX_DELTAS_PER_BATCH: usize = 200;
pub const MAX_ENVELOPE_BYTES: usize = 5 * 1024 * 1024;
pub const MAX_BLOB_BYTES: u64 = 25 * 1024 * 1024;
pub const PRESIGN_EXPIRES_SECS: u64 = 300;

/// Backend application orchestrating device auth, E2EE delta sync logs,
/// and Cloudflare R2 presigned blob ticket authorization.
pub struct SyncServerApp {
    users: Arc<dyn UserDeviceRepository>,
    deltas: Arc<dyn DeltaLogRepository>,
    blobs: Arc<dyn BlobRegistryRepository>,
    presigner: Arc<dyn ObjectPresigner>,
    tokens: Arc<dyn TokenService>,
    wakeup: Arc<dyn WakeupPublisher>,
}

impl SyncServerApp {
    pub fn new(
        users: Arc<dyn UserDeviceRepository>,
        deltas: Arc<dyn DeltaLogRepository>,
        blobs: Arc<dyn BlobRegistryRepository>,
        presigner: Arc<dyn ObjectPresigner>,
        tokens: Arc<dyn TokenService>,
        wakeup: Arc<dyn WakeupPublisher>,
    ) -> Self {
        Self {
            users,
            deltas,
            blobs,
            presigner,
            tokens,
            wakeup,
        }
    }

    pub async fn register_device(
        &self,
        req: RegisterDeviceRequest,
    ) -> ServerResult<RegisterDeviceResponse> {
        let email = req.email.trim().to_ascii_lowercase();
        if email.is_empty() || !email.contains('@') || email.len() > 254 {
            return Err(ServerError::Validation("invalid email address".into()));
        }

        let device_name = req.device_name.trim();
        if device_name.is_empty() || device_name.len() > 128 {
            return Err(ServerError::Validation(
                "device_name must be 1..=128 characters".into(),
            ));
        }

        let platform = req.platform.trim();
        if platform.is_empty() || platform.len() > 32 {
            return Err(ServerError::Validation(
                "platform must be 1..=32 characters".into(),
            ));
        }

        let user_id = self
            .users
            .upsert_user_and_device(&email, &req.device_id, device_name, platform)
            .await?;

        let access_token = self.tokens.issue(&user_id, &req.device_id)?;

        Ok(RegisterDeviceResponse {
            user_id,
            device_id: req.device_id,
            access_token,
        })
    }

    pub async fn authenticate_bearer(
        &self,
        header_value: Option<&str>,
    ) -> ServerResult<AuthenticatedDevice> {
        let raw = header_value.ok_or(ServerError::Unauthorized)?;
        let token = raw
            .strip_prefix("Bearer ")
            .or_else(|| raw.strip_prefix("bearer "))
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .ok_or(ServerError::Unauthorized)?;

        self.authenticate_token(token).await
    }

    pub async fn authenticate_token(&self, token: &str) -> ServerResult<AuthenticatedDevice> {
        let auth = self.tokens.verify(token)?;
        let belongs = self
            .users
            .device_belongs_to_user(&auth.user_id, &auth.device_id)
            .await?;
        if !belongs {
            return Err(ServerError::Unauthorized);
        }
        Ok(auth)
    }

    pub async fn push_deltas(
        &self,
        auth: &AuthenticatedDevice,
        req: PushDeltasRequest,
    ) -> ServerResult<PushDeltasResponse> {
        if auth.device_id != req.device_id {
            return Err(ServerError::Forbidden);
        }
        if req.deltas.len() > MAX_DELTAS_PER_BATCH {
            return Err(ServerError::PayloadTooLarge(format!(
                "batch exceeds {MAX_DELTAS_PER_BATCH} deltas"
            )));
        }
        for delta in &req.deltas {
            if delta.envelope.ciphertext.is_empty() {
                return Err(ServerError::Validation(
                    "delta ciphertext must not be empty".into(),
                ));
            }
            if delta.envelope.ciphertext.len() > MAX_ENVELOPE_BYTES {
                return Err(ServerError::PayloadTooLarge(format!(
                    "delta envelope exceeds {MAX_ENVELOPE_BYTES} bytes"
                )));
            }
        }

        let accepted_count = req.deltas.len();
        if accepted_count == 0 {
            let (_, next_cursor, _) = self
                .deltas
                .pull_deltas_since(&auth.user_id, 0, 1)
                .await?;
            return Ok(PushDeltasResponse {
                accepted_count: 0,
                latest_sync_seq: next_cursor,
            });
        }

        let latest_sync_seq = self.deltas.append_deltas(&auth.user_id, req.deltas).await?;

        self.wakeup.publish(
            &auth.user_id,
            SyncWakeupEvent::NewDeltas {
                latest_sync_seq,
                origin_device_id: auth.device_id.clone(),
            },
        );

        Ok(PushDeltasResponse {
            accepted_count,
            latest_sync_seq,
        })
    }

    pub async fn pull_deltas(
        &self,
        auth: &AuthenticatedDevice,
        req: PullDeltasRequest,
    ) -> ServerResult<PullDeltasResponse> {
        if auth.device_id != req.device_id {
            return Err(ServerError::Forbidden);
        }
        let limit = req.limit.clamp(1, MAX_DELTAS_PER_BATCH);
        let (deltas, next_cursor, has_more) = self
            .deltas
            .pull_deltas_since(&auth.user_id, req.since_seq, limit)
            .await?;

        Ok(PullDeltasResponse {
            deltas,
            next_cursor,
            has_more,
        })
    }

    pub async fn issue_blob_ticket(
        &self,
        auth: &AuthenticatedDevice,
        req: BlobTicketRequest,
    ) -> ServerResult<BlobTicketResponse> {
        if req.size_bytes == 0 || req.size_bytes > MAX_BLOB_BYTES {
            return Err(ServerError::PayloadTooLarge(format!(
                "blob size must be between 1 and {MAX_BLOB_BYTES} bytes"
            )));
        }

        let object_key = format!("users/{}/blobs/{}", auth.user_id, req.blob_id);
        let already_exists = self.blobs.blob_exists(&auth.user_id, &req.blob_id).await?;

        let (presigned_url, expires_at) = match req.direction {
            BlobTransferDirection::Upload => {
                if !already_exists {
                    self.blobs
                        .record_blob(&auth.user_id, &req.blob_id, req.size_bytes)
                        .await?;
                }
                self.presigner
                    .presign_put(&object_key, PRESIGN_EXPIRES_SECS)?
            }
            BlobTransferDirection::Download => self
                .presigner
                .presign_get(&object_key, PRESIGN_EXPIRES_SECS)?,
        };

        Ok(BlobTicketResponse {
            blob_id: req.blob_id,
            presigned_url,
            expires_at,
            already_exists,
        })
    }
}

#[cfg(test)]
mod tests {
    use std::collections::{HashMap, HashSet};
    use std::sync::Mutex;

    use async_trait::async_trait;
    use chrono::{DateTime, Duration, Utc};
    use pasting_domain::{BlobId, DeviceId, HlcTimestamp, OutboxEntityKind, OutboxOperation};
    use pasting_protocol::{EncryptedEnvelope, PROTOCOL_SCHEMA_VERSION, SyncDeltaRecord};

    use super::*;

    #[derive(Default)]
    struct FakeStore {
        users: Mutex<HashMap<String, String>>,
        devices: Mutex<HashSet<(String, String)>>,
        logs: Mutex<HashMap<String, Vec<SyncDeltaRecord>>>,
        blobs: Mutex<HashSet<(String, String)>>,
        events: Mutex<Vec<(String, SyncWakeupEvent)>>,
    }

    #[async_trait]
    impl UserDeviceRepository for FakeStore {
        async fn upsert_user_and_device(
            &self,
            email: &str,
            device_id: &DeviceId,
            _device_name: &str,
            _platform: &str,
        ) -> ServerResult<String> {
            let mut users = self.users.lock().unwrap();
            let next_idx = users.len() + 1;
            let user_id = users
                .entry(email.to_string())
                .or_insert_with(|| format!("user-{next_idx}"))
                .clone();
            self.devices
                .lock()
                .unwrap()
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
                .unwrap()
                .contains(&(user_id.to_string(), device_id.as_str().to_string())))
        }
    }

    #[async_trait]
    impl DeltaLogRepository for FakeStore {
        async fn append_deltas(
            &self,
            user_id: &str,
            deltas: Vec<SyncDeltaRecord>,
        ) -> ServerResult<u64> {
            let mut logs = self.logs.lock().unwrap();
            let entry = logs.entry(user_id.to_string()).or_default();
            for mut delta in deltas {
                delta.sync_seq = (entry.len() as u64) + 1;
                entry.push(delta);
            }
            Ok(entry.len() as u64)
        }

        async fn pull_deltas_since(
            &self,
            user_id: &str,
            since_seq: u64,
            limit: usize,
        ) -> ServerResult<(Vec<SyncDeltaRecord>, u64, bool)> {
            let logs = self.logs.lock().unwrap();
            let Some(entries) = logs.get(user_id) else {
                return Ok((vec![], since_seq, false));
            };
            let matched: Vec<SyncDeltaRecord> = entries
                .iter()
                .filter(|d| d.sync_seq > since_seq)
                .take(limit)
                .cloned()
                .collect();
            let next_cursor = matched.last().map_or(since_seq, |d| d.sync_seq);
            let has_more = (entries.len() as u64) > next_cursor;
            Ok((matched, next_cursor, has_more))
        }
    }

    #[async_trait]
    impl BlobRegistryRepository for FakeStore {
        async fn blob_exists(&self, user_id: &str, blob_id: &BlobId) -> ServerResult<bool> {
            Ok(self
                .blobs
                .lock()
                .unwrap()
                .contains(&(user_id.to_string(), blob_id.as_str().to_string())))
        }

        async fn record_blob(
            &self,
            user_id: &str,
            blob_id: &BlobId,
            _size_bytes: u64,
        ) -> ServerResult<()> {
            self.blobs
                .lock()
                .unwrap()
                .insert((user_id.to_string(), blob_id.as_str().to_string()));
            Ok(())
        }
    }

    impl ObjectPresigner for FakeStore {
        fn presign_put(
            &self,
            object_key: &str,
            expires_secs: u64,
        ) -> ServerResult<(String, DateTime<Utc>)> {
            Ok((
                format!("https://r2.example/{object_key}?op=put"),
                Utc::now() + Duration::seconds(i64::try_from(expires_secs).unwrap_or(300)),
            ))
        }

        fn presign_get(
            &self,
            object_key: &str,
            expires_secs: u64,
        ) -> ServerResult<(String, DateTime<Utc>)> {
            Ok((
                format!("https://r2.example/{object_key}?op=get"),
                Utc::now() + Duration::seconds(i64::try_from(expires_secs).unwrap_or(300)),
            ))
        }
    }

    impl TokenService for FakeStore {
        fn issue(&self, user_id: &str, device_id: &DeviceId) -> ServerResult<String> {
            Ok(format!("{user_id}:{device_id}"))
        }

        fn verify(&self, token: &str) -> ServerResult<AuthenticatedDevice> {
            let (u, d) = token.split_once(':').ok_or(ServerError::Unauthorized)?;
            Ok(AuthenticatedDevice {
                user_id: u.to_string(),
                device_id: DeviceId::new(d).map_err(|_| ServerError::Unauthorized)?,
            })
        }
    }

    impl WakeupPublisher for FakeStore {
        fn publish(&self, user_id: &str, event: SyncWakeupEvent) {
            self.events.lock().unwrap().push((user_id.to_string(), event));
        }
    }

    fn build_app() -> (Arc<FakeStore>, SyncServerApp) {
        let store = Arc::new(FakeStore::default());
        let app = SyncServerApp::new(
            store.clone(),
            store.clone(),
            store.clone(),
            store.clone(),
            store.clone(),
            store.clone(),
        );
        (store, app)
    }

    fn sample_delta(device_id: DeviceId) -> SyncDeltaRecord {
        SyncDeltaRecord {
            sync_seq: 0,
            entity_kind: OutboxEntityKind::ClipboardItem,
            entity_id: "item-1".into(),
            operation: OutboxOperation::Upsert,
            hlc: HlcTimestamp::new(1_000, 0, device_id),
            envelope: EncryptedEnvelope {
                schema_version: PROTOCOL_SCHEMA_VERSION,
                key_id: "k1".into(),
                nonce: [7u8; 24],
                ciphertext: vec![1, 2, 3, 4],
            },
            created_at: Utc::now(),
        }
    }

    #[tokio::test]
    async fn validates_registration_and_enforces_device_and_tenant_isolation() {
        let (store, app) = build_app();

        // Invalid email rejected
        let bad = app
            .register_device(RegisterDeviceRequest {
                email: "not-an-email".into(),
                device_id: DeviceId::new("dev-a").unwrap(),
                device_name: "Mac".into(),
                platform: "macos".into(),
            })
            .await;
        assert!(matches!(bad, Err(ServerError::Validation(_))));

        // Alice and Bob registered separately
        let alice = app
            .register_device(RegisterDeviceRequest {
                email: "alice@verstand.dev".into(),
                device_id: DeviceId::new("alice-mac").unwrap(),
                device_name: "Alice Mac".into(),
                platform: "macos".into(),
            })
            .await
            .unwrap();
        let bob = app
            .register_device(RegisterDeviceRequest {
                email: "bob@verstand.dev".into(),
                device_id: DeviceId::new("bob-mac").unwrap(),
                device_name: "Bob Mac".into(),
                platform: "macos".into(),
            })
            .await
            .unwrap();

        let alice_auth = app
            .authenticate_bearer(Some(&format!("Bearer {}", alice.access_token)))
            .await
            .unwrap();
        let bob_auth = app
            .authenticate_bearer(Some(&format!("Bearer {}", bob.access_token)))
            .await
            .unwrap();

        // Mismatched device_id rejected with Forbidden
        let spoofed = app
            .push_deltas(
                &alice_auth,
                PushDeltasRequest {
                    device_id: bob.device_id.clone(),
                    deltas: vec![sample_delta(bob.device_id.clone())],
                },
            )
            .await;
        assert!(matches!(spoofed, Err(ServerError::Forbidden)));

        // Alice pushes one delta -> triggers wakeup event
        let push = app
            .push_deltas(
                &alice_auth,
                PushDeltasRequest {
                    device_id: alice.device_id.clone(),
                    deltas: vec![sample_delta(alice.device_id.clone())],
                },
            )
            .await
            .unwrap();
        assert_eq!(push.accepted_count, 1);
        assert_eq!(push.latest_sync_seq, 1);
        assert_eq!(store.events.lock().unwrap().len(), 1);

        // Bob cannot see Alice's deltas
        let bob_pull = app
            .pull_deltas(
                &bob_auth,
                PullDeltasRequest {
                    device_id: bob.device_id,
                    since_seq: 0,
                    limit: 50,
                },
            )
            .await
            .unwrap();
        assert_eq!(bob_pull.deltas.len(), 0);
    }

    #[tokio::test]
    async fn validates_blob_sizes_and_marks_duplicate_uploads_existing() {
        let (_store, app) = build_app();
        let reg = app
            .register_device(RegisterDeviceRequest {
                email: "sofia@verstand.dev".into(),
                device_id: DeviceId::new("sofia-mac").unwrap(),
                device_name: "Sofia Air".into(),
                platform: "macos".into(),
            })
            .await
            .unwrap();
        let auth = app
            .authenticate_bearer(Some(&format!("Bearer {}", reg.access_token)))
            .await
            .unwrap();

        let blob_id = BlobId::from_bytes(b"encrypted-image-bytes");

        // Oversized blob rejected
        let too_big = app
            .issue_blob_ticket(
                &auth,
                BlobTicketRequest {
                    blob_id: blob_id.clone(),
                    size_bytes: MAX_BLOB_BYTES + 1,
                    direction: BlobTransferDirection::Upload,
                },
            )
            .await;
        assert!(matches!(too_big, Err(ServerError::PayloadTooLarge(_))));

        // First upload marks already_exists = false, second = true
        let t1 = app
            .issue_blob_ticket(
                &auth,
                BlobTicketRequest {
                    blob_id: blob_id.clone(),
                    size_bytes: 1024,
                    direction: BlobTransferDirection::Upload,
                },
            )
            .await
            .unwrap();
        assert!(!t1.already_exists);
        assert!(t1.presigned_url.contains(&format!("users/{}/blobs/{blob_id}", reg.user_id)));

        let t2 = app
            .issue_blob_ticket(
                &auth,
                BlobTicketRequest {
                    blob_id,
                    size_bytes: 1024,
                    direction: BlobTransferDirection::Upload,
                },
            )
            .await
            .unwrap();
        assert!(t2.already_exists);
    }
}
