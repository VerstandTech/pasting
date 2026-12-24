use async_trait::async_trait;
use chrono::{DateTime, Utc};
use pasting_domain::{BlobId, DeviceId, HlcTimestamp, OutboxEntityKind, OutboxOperation};
use pasting_protocol::{EncryptedEnvelope, SyncDeltaRecord};
use pasting_server_app::{
    BlobRegistryRepository, DeltaLogRepository, ServerError, ServerResult, UserDeviceRepository,
};
use sqlx::{PgPool, Row};
use uuid::Uuid;

/// `PostgreSQL` adapter implementing user/device registry, monotonic per-user E2EE delta log,
/// and Cloudflare R2 blob metadata registry.
///
/// Uses runtime `sqlx::query` so workspace builds stay green without requiring a live `DATABASE_URL`
/// at compile time.
#[derive(Clone)]
pub struct PostgresServerStore {
    pool: PgPool,
}

impl PostgresServerStore {
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }

    pub async fn connect(database_url: &str) -> ServerResult<Self> {
        let pool = PgPool::connect(database_url)
            .await
            .map_err(|err| ServerError::Storage(format!("connect postgres: {err}")))?;
        Ok(Self { pool })
    }

    pub async fn run_migrations(&self) -> ServerResult<()> {
        sqlx::migrate!("../../apps/server/migrations")
            .run(&self.pool)
            .await
            .map_err(|err| ServerError::Storage(format!("run migrations: {err}")))
    }
}

#[async_trait]
impl UserDeviceRepository for PostgresServerStore {
    async fn upsert_user_and_device(
        &self,
        email: &str,
        device_id: &DeviceId,
        device_name: &str,
        platform: &str,
    ) -> ServerResult<String> {
        let mut tx = self.pool.begin().await.map_err(pg_err)?;
        let candidate_id = Uuid::now_v7();

        let user_row = sqlx::query(
            r"
            INSERT INTO users (id, email)
            VALUES ($1, $2)
            ON CONFLICT (email) DO UPDATE SET email = EXCLUDED.email
            RETURNING id
            ",
        )
        .bind(candidate_id)
        .bind(email)
        .fetch_one(&mut *tx)
        .await
        .map_err(pg_err)?;

        let user_id: Uuid = user_row.get("id");

        sqlx::query(
            r"
            INSERT INTO devices (user_id, device_id, device_name, platform)
            VALUES ($1, $2, $3, $4)
            ON CONFLICT (user_id, device_id) DO UPDATE SET
                device_name = EXCLUDED.device_name,
                platform    = EXCLUDED.platform,
                revoked_at  = NULL
            ",
        )
        .bind(user_id)
        .bind(device_id.as_str())
        .bind(device_name)
        .bind(platform)
        .execute(&mut *tx)
        .await
        .map_err(pg_err)?;

        tx.commit().await.map_err(pg_err)?;
        Ok(user_id.to_string())
    }

    async fn device_belongs_to_user(
        &self,
        user_id: &str,
        device_id: &DeviceId,
    ) -> ServerResult<bool> {
        let uid = Uuid::parse_str(user_id).map_err(|_| ServerError::Unauthorized)?;
        let row = sqlx::query(
            r"
            SELECT 1 FROM devices
            WHERE user_id = $1 AND device_id = $2 AND revoked_at IS NULL
            LIMIT 1
            ",
        )
        .bind(uid)
        .bind(device_id.as_str())
        .fetch_optional(&self.pool)
        .await
        .map_err(pg_err)?;

        Ok(row.is_some())
    }
}

#[async_trait]
impl DeltaLogRepository for PostgresServerStore {
    async fn append_deltas(
        &self,
        user_id: &str,
        deltas: Vec<SyncDeltaRecord>,
    ) -> ServerResult<u64> {
        let uid = Uuid::parse_str(user_id).map_err(|_| ServerError::Unauthorized)?;
        let mut tx = self.pool.begin().await.map_err(pg_err)?;

        // Lock user row to guarantee gap-free, strictly monotonic per-user sync_seq
        let seq_row = sqlx::query("SELECT last_sync_seq FROM users WHERE id = $1 FOR UPDATE")
            .bind(uid)
            .fetch_one(&mut *tx)
            .await
            .map_err(pg_err)?;
        let mut seq: i64 = seq_row.get("last_sync_seq");

        for delta in deltas {
            seq = seq.saturating_add(1);
            let envelope_json = serde_json::to_value(&delta.envelope)
                .map_err(|err| ServerError::Storage(format!("serialize envelope: {err}")))?;

            sqlx::query(
                r"
                INSERT INTO sync_deltas (
                    user_id, sync_seq, entity_kind, entity_id, operation,
                    hlc_wall_ms, hlc_logical, hlc_device_id, envelope_json, created_at
                ) VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10)
                ",
            )
            .bind(uid)
            .bind(seq)
            .bind(entity_kind_str(delta.entity_kind))
            .bind(delta.entity_id)
            .bind(operation_str(delta.operation))
            .bind(delta.hlc.wall_ms)
            .bind(i64::from(delta.hlc.logical))
            .bind(delta.hlc.device_id.as_str())
            .bind(envelope_json)
            .bind(delta.created_at)
            .execute(&mut *tx)
            .await
            .map_err(pg_err)?;
        }

        sqlx::query("UPDATE users SET last_sync_seq = $1 WHERE id = $2")
            .bind(seq)
            .bind(uid)
            .execute(&mut *tx)
            .await
            .map_err(pg_err)?;

        tx.commit().await.map_err(pg_err)?;
        Ok(u64::try_from(seq).unwrap_or(0))
    }

    async fn pull_deltas_since(
        &self,
        user_id: &str,
        since_seq: u64,
        limit: usize,
    ) -> ServerResult<(Vec<SyncDeltaRecord>, u64, bool)> {
        let uid = Uuid::parse_str(user_id).map_err(|_| ServerError::Unauthorized)?;
        let since_i64 = i64::try_from(since_seq).unwrap_or(i64::MAX);
        let fetch_limit = i64::try_from(limit.saturating_add(1)).unwrap_or(201);

        let rows = sqlx::query(
            r"
            SELECT sync_seq, entity_kind, entity_id, operation,
                   hlc_wall_ms, hlc_logical, hlc_device_id, envelope_json, created_at
            FROM sync_deltas
            WHERE user_id = $1 AND sync_seq > $2
            ORDER BY sync_seq ASC
            LIMIT $3
            ",
        )
        .bind(uid)
        .bind(since_i64)
        .bind(fetch_limit)
        .fetch_all(&self.pool)
        .await
        .map_err(pg_err)?;

        let has_more = rows.len() > limit;
        let mut deltas = Vec::with_capacity(limit.min(rows.len()));
        let mut next_cursor = since_seq;

        for row in rows.into_iter().take(limit) {
            let sync_seq_i64: i64 = row.get("sync_seq");
            let sync_seq = u64::try_from(sync_seq_i64).unwrap_or(0);
            let kind_raw: String = row.get("entity_kind");
            let op_raw: String = row.get("operation");
            let hlc_dev_raw: String = row.get("hlc_device_id");
            let hlc_logical_i64: i64 = row.get("hlc_logical");
            let envelope_val: serde_json::Value = row.get("envelope_json");
            let created_at: DateTime<Utc> = row.get("created_at");

            let envelope: EncryptedEnvelope = serde_json::from_value(envelope_val)
                .map_err(|err| ServerError::Storage(format!("decode envelope: {err}")))?;

            let entity_kind = parse_entity_kind(&kind_raw)?;
            let operation = parse_operation(&op_raw)?;
            let hlc_device = DeviceId::new(hlc_dev_raw)
                .map_err(|err| ServerError::Storage(format!("invalid hlc device_id: {err}")))?;

            next_cursor = sync_seq;
            deltas.push(SyncDeltaRecord {
                sync_seq,
                entity_kind,
                entity_id: row.get("entity_id"),
                operation,
                hlc: HlcTimestamp::new(
                    row.get("hlc_wall_ms"),
                    u32::try_from(hlc_logical_i64).unwrap_or(0),
                    hlc_device,
                ),
                envelope,
                created_at,
            });
        }

        Ok((deltas, next_cursor, has_more))
    }
}

#[async_trait]
impl BlobRegistryRepository for PostgresServerStore {
    async fn blob_exists(&self, user_id: &str, blob_id: &BlobId) -> ServerResult<bool> {
        let uid = Uuid::parse_str(user_id).map_err(|_| ServerError::Unauthorized)?;
        let row = sqlx::query(
            "SELECT 1 FROM user_blobs WHERE user_id = $1 AND blob_id = $2 LIMIT 1",
        )
        .bind(uid)
        .bind(blob_id.as_str())
        .fetch_optional(&self.pool)
        .await
        .map_err(pg_err)?;

        Ok(row.is_some())
    }

    async fn record_blob(
        &self,
        user_id: &str,
        blob_id: &BlobId,
        size_bytes: u64,
    ) -> ServerResult<()> {
        let uid = Uuid::parse_str(user_id).map_err(|_| ServerError::Unauthorized)?;
        let size_i64 = i64::try_from(size_bytes).unwrap_or(i64::MAX);
        sqlx::query(
            r"
            INSERT INTO user_blobs (user_id, blob_id, size_bytes)
            VALUES ($1, $2, $3)
            ON CONFLICT (user_id, blob_id) DO NOTHING
            ",
        )
        .bind(uid)
        .bind(blob_id.as_str())
        .bind(size_i64)
        .execute(&self.pool)
        .await
        .map_err(pg_err)?;

        Ok(())
    }
}

const fn entity_kind_str(kind: OutboxEntityKind) -> &'static str {
    match kind {
        OutboxEntityKind::ClipboardItem => "clipboard_item",
        OutboxEntityKind::Collection => "collection",
    }
}

fn parse_entity_kind(raw: &str) -> ServerResult<OutboxEntityKind> {
    match raw {
        "clipboard_item" => Ok(OutboxEntityKind::ClipboardItem),
        "collection" => Ok(OutboxEntityKind::Collection),
        other => Err(ServerError::Storage(format!("unknown entity_kind: {other}"))),
    }
}

const fn operation_str(op: OutboxOperation) -> &'static str {
    match op {
        OutboxOperation::Upsert => "upsert",
        OutboxOperation::Delete => "delete",
    }
}

fn parse_operation(raw: &str) -> ServerResult<OutboxOperation> {
    match raw {
        "upsert" => Ok(OutboxOperation::Upsert),
        "delete" => Ok(OutboxOperation::Delete),
        other => Err(ServerError::Storage(format!("unknown operation: {other}"))),
    }
}

#[allow(clippy::needless_pass_by_value)]
fn pg_err(err: sqlx::Error) -> ServerError {
    ServerError::Storage(err.to_string())
}
