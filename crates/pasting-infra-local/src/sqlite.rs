use std::collections::BTreeSet;
use std::path::Path;
use std::sync::Mutex;

use chrono::{DateTime, Utc};
use pasting_domain::ports::{
    CollectionRepository, HistoryFilter, ItemRepository, OutboxRepository,
};
use pasting_domain::{
    ClipKind, ClipPayload, ClipboardItem, Collection, CollectionId, ContentHash, DeviceId,
    DomainError, DomainResult, HlcTimestamp, ItemId, OutboxEntityKind, OutboxEntry,
    OutboxOperation, SourceApp, SyncCursor,
};
use rusqlite::{Connection, OptionalExtension, params};

const SCHEMA_SQL: &str = r"
PRAGMA journal_mode = WAL;
PRAGMA foreign_keys = ON;

CREATE TABLE IF NOT EXISTS clipboard_items (
    id                 TEXT PRIMARY KEY,
    content_hash       TEXT NOT NULL,
    kind               TEXT NOT NULL,
    payload_json       TEXT NOT NULL,
    searchable_text    TEXT NOT NULL,
    source_app_json    TEXT,
    origin_device_id   TEXT NOT NULL,
    origin_device_name TEXT NOT NULL,
    is_pinned          INTEGER NOT NULL DEFAULT 0,
    created_at         TEXT NOT NULL,
    updated_at         TEXT NOT NULL,
    hlc_wall_ms        INTEGER NOT NULL,
    hlc_logical        INTEGER NOT NULL,
    hlc_device_id      TEXT NOT NULL,
    deleted_at         TEXT
);

CREATE INDEX IF NOT EXISTS idx_items_active_updated
    ON clipboard_items (deleted_at, is_pinned DESC, updated_at DESC);

CREATE INDEX IF NOT EXISTS idx_items_active_hash
    ON clipboard_items (content_hash)
    WHERE deleted_at IS NULL;

CREATE VIRTUAL TABLE IF NOT EXISTS clipboard_items_fts USING fts5(
    item_id UNINDEXED,
    searchable_text,
    tokenize = 'unicode61'
);

CREATE TABLE IF NOT EXISTS collections (
    id            TEXT PRIMARY KEY,
    name          TEXT NOT NULL,
    color_hex     TEXT NOT NULL,
    sort_order    INTEGER NOT NULL DEFAULT 0,
    created_at    TEXT NOT NULL,
    updated_at    TEXT NOT NULL,
    hlc_wall_ms   INTEGER NOT NULL,
    hlc_logical   INTEGER NOT NULL,
    hlc_device_id TEXT NOT NULL,
    deleted_at    TEXT
);

CREATE TABLE IF NOT EXISTS item_collections (
    item_id       TEXT NOT NULL REFERENCES clipboard_items(id) ON DELETE CASCADE,
    collection_id TEXT NOT NULL REFERENCES collections(id) ON DELETE CASCADE,
    PRIMARY KEY (item_id, collection_id)
);

CREATE TABLE IF NOT EXISTS sync_outbox (
    id            INTEGER PRIMARY KEY AUTOINCREMENT,
    entity_kind   TEXT NOT NULL,
    entity_id     TEXT NOT NULL,
    operation     TEXT NOT NULL,
    payload_json  TEXT NOT NULL,
    hlc_wall_ms   INTEGER NOT NULL,
    hlc_logical   INTEGER NOT NULL,
    hlc_device_id TEXT NOT NULL,
    created_at    TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS sync_meta (
    key   TEXT PRIMARY KEY,
    value TEXT NOT NULL
);
";

/// Local-first `SQLite` + FTS5 adapter shared by Desktop and future Mobile FFI.
pub struct SqliteStore {
    conn: Mutex<Connection>,
}

impl SqliteStore {
    pub fn open(path: impl AsRef<Path>) -> DomainResult<Self> {
        let conn = Connection::open(path)
            .map_err(|err| DomainError::Storage(format!("open sqlite: {err}")))?;
        Self::init(conn)
    }

    pub fn open_in_memory() -> DomainResult<Self> {
        let conn = Connection::open_in_memory()
            .map_err(|err| DomainError::Storage(format!("open sqlite in memory: {err}")))?;
        Self::init(conn)
    }

    fn init(conn: Connection) -> DomainResult<Self> {
        conn.execute_batch(SCHEMA_SQL)
            .map_err(|err| DomainError::Storage(format!("init sqlite schema: {err}")))?;
        Ok(Self {
            conn: Mutex::new(conn),
        })
    }

    fn load_collection_ids(
        conn: &Connection,
        item_id: &str,
    ) -> DomainResult<BTreeSet<CollectionId>> {
        let mut stmt = conn
            .prepare("SELECT collection_id FROM item_collections WHERE item_id = ?1")
            .map_err(storage_err)?;
        let rows = stmt
            .query_map(params![item_id], |row| row.get::<_, String>(0))
            .map_err(storage_err)?;

        let mut set = BTreeSet::new();
        for row in rows {
            let raw = row.map_err(storage_err)?;
            set.insert(CollectionId::parse(&raw)?);
        }
        Ok(set)
    }

    fn row_to_item(conn: &Connection, row: &rusqlite::Row<'_>) -> DomainResult<ClipboardItem> {
        let id_str: String = row.get(0).map_err(storage_err)?;
        let hash_str: String = row.get(1).map_err(storage_err)?;
        let payload_json: String = row.get(2).map_err(storage_err)?;
        let source_app_json: Option<String> = row.get(3).map_err(storage_err)?;
        let origin_device_id: String = row.get(4).map_err(storage_err)?;
        let origin_device_name: String = row.get(5).map_err(storage_err)?;
        let is_pinned: i64 = row.get(6).map_err(storage_err)?;
        let created_at: String = row.get(7).map_err(storage_err)?;
        let updated_at: String = row.get(8).map_err(storage_err)?;
        let hlc_wall_ms: i64 = row.get(9).map_err(storage_err)?;
        let hlc_logical: u32 = row.get(10).map_err(storage_err)?;
        let hlc_device_id: String = row.get(11).map_err(storage_err)?;
        let deleted_at: Option<String> = row.get(12).map_err(storage_err)?;

        let payload: ClipPayload = serde_json::from_str(&payload_json).map_err(json_err)?;
        let source_app: Option<SourceApp> = source_app_json
            .as_deref()
            .map(serde_json::from_str)
            .transpose()
            .map_err(json_err)?;

        let collection_ids = Self::load_collection_ids(conn, &id_str)?;

        Ok(ClipboardItem {
            id: ItemId::parse(&id_str)?,
            content_hash: ContentHash::from_hex(hash_str)?,
            payload,
            source_app,
            origin_device_id: DeviceId::new(origin_device_id)?,
            origin_device_name,
            collection_ids,
            is_pinned: is_pinned != 0,
            created_at: parse_dt(&created_at)?,
            updated_at: parse_dt(&updated_at)?,
            hlc: HlcTimestamp::new(hlc_wall_ms, hlc_logical, DeviceId::new(hlc_device_id)?),
            deleted_at: deleted_at.as_deref().map(parse_dt).transpose()?,
        })
    }
}

impl ItemRepository for SqliteStore {
    fn save(&self, item: &ClipboardItem) -> DomainResult<()> {
        let mut conn = self.conn.lock().expect("sqlite mutex poisoned");
        let tx = conn.transaction().map_err(storage_err)?;

        let id_str = item.id.to_string();
        let kind_str = kind_to_str(item.kind());
        let payload_json = serde_json::to_string(&item.payload).map_err(json_err)?;
        let searchable_text = item.payload.searchable_text();
        let source_app_json = item
            .source_app
            .as_ref()
            .map(serde_json::to_string)
            .transpose()
            .map_err(json_err)?;

        tx.execute(
            r"
            INSERT INTO clipboard_items (
                id, content_hash, kind, payload_json, searchable_text, source_app_json,
                origin_device_id, origin_device_name, is_pinned,
                created_at, updated_at, hlc_wall_ms, hlc_logical, hlc_device_id, deleted_at
            ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15)
            ON CONFLICT(id) DO UPDATE SET
                content_hash       = excluded.content_hash,
                kind               = excluded.kind,
                payload_json       = excluded.payload_json,
                searchable_text    = excluded.searchable_text,
                source_app_json    = excluded.source_app_json,
                origin_device_id   = excluded.origin_device_id,
                origin_device_name = excluded.origin_device_name,
                is_pinned          = excluded.is_pinned,
                updated_at         = excluded.updated_at,
                hlc_wall_ms        = excluded.hlc_wall_ms,
                hlc_logical        = excluded.hlc_logical,
                hlc_device_id      = excluded.hlc_device_id,
                deleted_at         = excluded.deleted_at
            ",
            params![
                id_str,
                item.content_hash.as_str(),
                kind_str,
                payload_json,
                searchable_text,
                source_app_json,
                item.origin_device_id.as_str(),
                item.origin_device_name,
                i64::from(item.is_pinned),
                item.created_at.to_rfc3339(),
                item.updated_at.to_rfc3339(),
                item.hlc.wall_ms,
                item.hlc.logical,
                item.hlc.device_id.as_str(),
                item.deleted_at.map(|dt| dt.to_rfc3339()),
            ],
        )
        .map_err(storage_err)?;

        // Refresh FTS5 row
        tx.execute(
            "DELETE FROM clipboard_items_fts WHERE item_id = ?1",
            params![id_str],
        )
        .map_err(storage_err)?;
        if item.deleted_at.is_none() {
            tx.execute(
                "INSERT INTO clipboard_items_fts (item_id, searchable_text) VALUES (?1, ?2)",
                params![id_str, searchable_text],
            )
            .map_err(storage_err)?;
        }

        // Sync collection links
        tx.execute(
            "DELETE FROM item_collections WHERE item_id = ?1",
            params![id_str],
        )
        .map_err(storage_err)?;
        for col_id in &item.collection_ids {
            tx.execute(
                "INSERT OR IGNORE INTO item_collections (item_id, collection_id) VALUES (?1, ?2)",
                params![id_str, col_id.to_string()],
            )
            .map_err(storage_err)?;
        }

        tx.commit().map_err(storage_err)?;
        Ok(())
    }

    fn find_by_id(&self, id: ItemId) -> DomainResult<Option<ClipboardItem>> {
        let conn = self.conn.lock().expect("sqlite mutex poisoned");
        let mut stmt = conn
            .prepare(
                r"
                SELECT id, content_hash, payload_json, source_app_json,
                       origin_device_id, origin_device_name, is_pinned,
                       created_at, updated_at, hlc_wall_ms, hlc_logical, hlc_device_id, deleted_at
                FROM clipboard_items
                WHERE id = ?1
                ",
            )
            .map_err(storage_err)?;

        let mut rows = stmt.query(params![id.to_string()]).map_err(storage_err)?;
        match rows.next().map_err(storage_err)? {
            Some(row) => Ok(Some(Self::row_to_item(&conn, row)?)),
            None => Ok(None),
        }
    }

    fn find_active_by_hash(&self, hash: &ContentHash) -> DomainResult<Option<ClipboardItem>> {
        let conn = self.conn.lock().expect("sqlite mutex poisoned");
        let mut stmt = conn
            .prepare(
                r"
                SELECT id, content_hash, payload_json, source_app_json,
                       origin_device_id, origin_device_name, is_pinned,
                       created_at, updated_at, hlc_wall_ms, hlc_logical, hlc_device_id, deleted_at
                FROM clipboard_items
                WHERE content_hash = ?1 AND deleted_at IS NULL
                ORDER BY updated_at DESC
                LIMIT 1
                ",
            )
            .map_err(storage_err)?;

        let mut rows = stmt.query(params![hash.as_str()]).map_err(storage_err)?;
        match rows.next().map_err(storage_err)? {
            Some(row) => Ok(Some(Self::row_to_item(&conn, row)?)),
            None => Ok(None),
        }
    }

    fn search(&self, filter: &HistoryFilter) -> DomainResult<Vec<ClipboardItem>> {
        let conn = self.conn.lock().expect("sqlite mutex poisoned");
        let limit = if filter.limit == 0 { 50 } else { filter.limit };
        let fts_query = filter
            .query
            .as_deref()
            .map(build_fts_prefix_query)
            .filter(|q| !q.is_empty());

        let mut sql = String::from(
            r"
            SELECT i.id, i.content_hash, i.payload_json, i.source_app_json,
                   i.origin_device_id, i.origin_device_name, i.is_pinned,
                   i.created_at, i.updated_at, i.hlc_wall_ms, i.hlc_logical,
                   i.hlc_device_id, i.deleted_at
            FROM clipboard_items i
            ",
        );

        let mut binds: Vec<rusqlite::types::Value> = Vec::new();
        let mut clauses = vec!["i.deleted_at IS NULL".to_string()];

        if let Some(q) = fts_query {
            sql.push_str(" JOIN clipboard_items_fts f ON f.item_id = i.id ");
            clauses.push("f.searchable_text MATCH ?".to_string());
            binds.push(q.into());
        }

        if let Some(col_id) = filter.collection_id {
            sql.push_str(" JOIN item_collections ic ON ic.item_id = i.id ");
            clauses.push("ic.collection_id = ?".to_string());
            binds.push(col_id.to_string().into());
        }

        if let Some(kind) = filter.kind {
            clauses.push("i.kind = ?".to_string());
            binds.push(kind_to_str(kind).to_string().into());
        }

        if filter.pinned_only {
            clauses.push("i.is_pinned = 1".to_string());
        }

        sql.push_str(" WHERE ");
        sql.push_str(&clauses.join(" AND "));
        sql.push_str(" ORDER BY i.is_pinned DESC, i.updated_at DESC LIMIT ? OFFSET ?");

        binds.push(i64::try_from(limit).unwrap_or(50).into());
        binds.push(i64::try_from(filter.offset).unwrap_or(0).into());

        let mut stmt = conn.prepare(&sql).map_err(storage_err)?;
        let mut rows = stmt
            .query(rusqlite::params_from_iter(binds))
            .map_err(storage_err)?;

        let mut results = Vec::new();
        while let Some(row) = rows.next().map_err(storage_err)? {
            results.push(Self::row_to_item(&conn, row)?);
        }
        Ok(results)
    }

    fn prune_unpinned_older_than(&self, max_items: usize) -> DomainResult<usize> {
        let conn = self.conn.lock().expect("sqlite mutex poisoned");
        let keep = i64::try_from(max_items).unwrap_or(i64::MAX);
        let removed = conn
            .execute(
                r"
                DELETE FROM clipboard_items
                WHERE is_pinned = 0 AND deleted_at IS NULL
                  AND id NOT IN (
                      SELECT id FROM clipboard_items
                      WHERE is_pinned = 0 AND deleted_at IS NULL
                      ORDER BY updated_at DESC
                      LIMIT ?1
                  )
                ",
                params![keep],
            )
            .map_err(storage_err)?;
        Ok(removed)
    }
}

impl CollectionRepository for SqliteStore {
    fn save(&self, collection: &Collection) -> DomainResult<()> {
        let conn = self.conn.lock().expect("sqlite mutex poisoned");
        conn.execute(
            r"
            INSERT INTO collections (
                id, name, color_hex, sort_order, created_at, updated_at,
                hlc_wall_ms, hlc_logical, hlc_device_id, deleted_at
            ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)
            ON CONFLICT(id) DO UPDATE SET
                name          = excluded.name,
                color_hex     = excluded.color_hex,
                sort_order    = excluded.sort_order,
                updated_at    = excluded.updated_at,
                hlc_wall_ms   = excluded.hlc_wall_ms,
                hlc_logical   = excluded.hlc_logical,
                hlc_device_id = excluded.hlc_device_id,
                deleted_at    = excluded.deleted_at
            ",
            params![
                collection.id.to_string(),
                collection.name,
                collection.color_hex,
                collection.sort_order,
                collection.created_at.to_rfc3339(),
                collection.updated_at.to_rfc3339(),
                collection.hlc.wall_ms,
                collection.hlc.logical,
                collection.hlc.device_id.as_str(),
                collection.deleted_at.map(|dt| dt.to_rfc3339()),
            ],
        )
        .map_err(storage_err)?;
        Ok(())
    }

    fn find_by_id(&self, id: CollectionId) -> DomainResult<Option<Collection>> {
        let conn = self.conn.lock().expect("sqlite mutex poisoned");
        let mut stmt = conn
            .prepare(
                r"
                SELECT id, name, color_hex, sort_order, created_at, updated_at,
                       hlc_wall_ms, hlc_logical, hlc_device_id, deleted_at
                FROM collections
                WHERE id = ?1
                ",
            )
            .map_err(storage_err)?;

        let mut rows = stmt.query(params![id.to_string()]).map_err(storage_err)?;
        match rows.next().map_err(storage_err)? {
            Some(row) => Ok(Some(row_to_collection(row)?)),
            None => Ok(None),
        }
    }

    fn list_active(&self) -> DomainResult<Vec<Collection>> {
        let conn = self.conn.lock().expect("sqlite mutex poisoned");
        let mut stmt = conn
            .prepare(
                r"
                SELECT id, name, color_hex, sort_order, created_at, updated_at,
                       hlc_wall_ms, hlc_logical, hlc_device_id, deleted_at
                FROM collections
                WHERE deleted_at IS NULL
                ORDER BY sort_order ASC, name ASC
                ",
            )
            .map_err(storage_err)?;

        let mut rows = stmt.query([]).map_err(storage_err)?;
        let mut out = Vec::new();
        while let Some(row) = rows.next().map_err(storage_err)? {
            out.push(row_to_collection(row)?);
        }
        Ok(out)
    }
}

impl OutboxRepository for SqliteStore {
    fn enqueue(
        &self,
        entity_kind: OutboxEntityKind,
        entity_id: &str,
        operation: OutboxOperation,
        payload_json: &str,
        hlc: &HlcTimestamp,
        now: DateTime<Utc>,
    ) -> DomainResult<()> {
        let conn = self.conn.lock().expect("sqlite mutex poisoned");
        conn.execute(
            r"
            INSERT INTO sync_outbox (
                entity_kind, entity_id, operation, payload_json,
                hlc_wall_ms, hlc_logical, hlc_device_id, created_at
            ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
            ",
            params![
                entity_kind_to_str(entity_kind),
                entity_id,
                operation_to_str(operation),
                payload_json,
                hlc.wall_ms,
                hlc.logical,
                hlc.device_id.as_str(),
                now.to_rfc3339(),
            ],
        )
        .map_err(storage_err)?;
        Ok(())
    }

    fn pending(&self, limit: usize) -> DomainResult<Vec<OutboxEntry>> {
        let conn = self.conn.lock().expect("sqlite mutex poisoned");
        let mut stmt = conn
            .prepare(
                r"
                SELECT id, entity_kind, entity_id, operation, payload_json,
                       hlc_wall_ms, hlc_logical, hlc_device_id, created_at
                FROM sync_outbox
                ORDER BY id ASC
                LIMIT ?1
                ",
            )
            .map_err(storage_err)?;

        let mut rows = stmt
            .query(params![i64::try_from(limit).unwrap_or(100)])
            .map_err(storage_err)?;
        let mut entries = Vec::new();
        while let Some(row) = rows.next().map_err(storage_err)? {
            let kind_str: String = row.get(1).map_err(storage_err)?;
            let op_str: String = row.get(3).map_err(storage_err)?;
            let hlc_dev: String = row.get(7).map_err(storage_err)?;
            let created_str: String = row.get(8).map_err(storage_err)?;

            entries.push(OutboxEntry {
                id: row.get(0).map_err(storage_err)?,
                entity_kind: str_to_entity_kind(&kind_str)?,
                entity_id: row.get(2).map_err(storage_err)?,
                operation: str_to_operation(&op_str)?,
                payload_json: row.get(4).map_err(storage_err)?,
                hlc: HlcTimestamp::new(
                    row.get(5).map_err(storage_err)?,
                    row.get(6).map_err(storage_err)?,
                    DeviceId::new(hlc_dev)?,
                ),
                created_at: parse_dt(&created_str)?,
            });
        }
        Ok(entries)
    }

    fn mark_acked(&self, ids: &[i64]) -> DomainResult<()> {
        if ids.is_empty() {
            return Ok(());
        }
        let mut conn = self.conn.lock().expect("sqlite mutex poisoned");
        let tx = conn.transaction().map_err(storage_err)?;
        for id in ids {
            tx.execute("DELETE FROM sync_outbox WHERE id = ?1", params![id])
                .map_err(storage_err)?;
        }
        tx.commit().map_err(storage_err)?;
        Ok(())
    }

    fn get_sync_cursor(&self) -> DomainResult<SyncCursor> {
        let conn = self.conn.lock().expect("sqlite mutex poisoned");
        let raw: Option<String> = conn
            .query_row(
                "SELECT value FROM sync_meta WHERE key = 'sync_cursor'",
                [],
                |row| row.get(0),
            )
            .optional()
            .map_err(storage_err)?;

        match raw {
            Some(val) => val
                .parse::<u64>()
                .map(SyncCursor)
                .map_err(|err| DomainError::Storage(format!("invalid sync cursor: {err}"))),
            None => Ok(SyncCursor(0)),
        }
    }

    fn set_sync_cursor(&self, cursor: SyncCursor) -> DomainResult<()> {
        let conn = self.conn.lock().expect("sqlite mutex poisoned");
        conn.execute(
            r"
            INSERT INTO sync_meta (key, value) VALUES ('sync_cursor', ?1)
            ON CONFLICT(key) DO UPDATE SET value = excluded.value
            ",
            params![cursor.0.to_string()],
        )
        .map_err(storage_err)?;
        Ok(())
    }
}

fn row_to_collection(row: &rusqlite::Row<'_>) -> DomainResult<Collection> {
    let id_str: String = row.get(0).map_err(storage_err)?;
    let created_at: String = row.get(4).map_err(storage_err)?;
    let updated_at: String = row.get(5).map_err(storage_err)?;
    let hlc_dev: String = row.get(8).map_err(storage_err)?;
    let deleted_at: Option<String> = row.get(9).map_err(storage_err)?;

    Ok(Collection {
        id: CollectionId::parse(&id_str)?,
        name: row.get(1).map_err(storage_err)?,
        color_hex: row.get(2).map_err(storage_err)?,
        sort_order: row.get(3).map_err(storage_err)?,
        created_at: parse_dt(&created_at)?,
        updated_at: parse_dt(&updated_at)?,
        hlc: HlcTimestamp::new(
            row.get(6).map_err(storage_err)?,
            row.get(7).map_err(storage_err)?,
            DeviceId::new(hlc_dev)?,
        ),
        deleted_at: deleted_at.as_deref().map(parse_dt).transpose()?,
    })
}

fn build_fts_prefix_query(input: &str) -> String {
    input
        .split_whitespace()
        .filter_map(|token| {
            let cleaned: String = token
                .chars()
                .filter(|c| c.is_alphanumeric() || *c == '_')
                .collect();
            if cleaned.is_empty() {
                None
            } else {
                Some(format!("\"{cleaned}\"*"))
            }
        })
        .collect::<Vec<_>>()
        .join(" AND ")
}

const fn kind_to_str(kind: ClipKind) -> &'static str {
    match kind {
        ClipKind::PlainText => "plain_text",
        ClipKind::RichText => "rich_text",
        ClipKind::Link => "link",
        ClipKind::Code => "code",
        ClipKind::Color => "color",
        ClipKind::Image => "image",
        ClipKind::Files => "files",
    }
}

const fn entity_kind_to_str(kind: OutboxEntityKind) -> &'static str {
    match kind {
        OutboxEntityKind::ClipboardItem => "clipboard_item",
        OutboxEntityKind::Collection => "collection",
    }
}

fn str_to_entity_kind(s: &str) -> DomainResult<OutboxEntityKind> {
    match s {
        "clipboard_item" => Ok(OutboxEntityKind::ClipboardItem),
        "collection" => Ok(OutboxEntityKind::Collection),
        other => Err(DomainError::Storage(format!(
            "unknown outbox entity_kind: {other}"
        ))),
    }
}

const fn operation_to_str(op: OutboxOperation) -> &'static str {
    match op {
        OutboxOperation::Upsert => "upsert",
        OutboxOperation::Delete => "delete",
    }
}

fn str_to_operation(s: &str) -> DomainResult<OutboxOperation> {
    match s {
        "upsert" => Ok(OutboxOperation::Upsert),
        "delete" => Ok(OutboxOperation::Delete),
        other => Err(DomainError::Storage(format!(
            "unknown outbox operation: {other}"
        ))),
    }
}

fn parse_dt(raw: &str) -> DomainResult<DateTime<Utc>> {
    DateTime::parse_from_rfc3339(raw)
        .map(|dt| dt.with_timezone(&Utc))
        .map_err(|err| DomainError::Storage(format!("invalid RFC3339 timestamp '{raw}': {err}")))
}

#[allow(clippy::needless_pass_by_value)]
fn storage_err(err: rusqlite::Error) -> DomainError {
    DomainError::Storage(err.to_string())
}

#[allow(clippy::needless_pass_by_value)]
fn json_err(err: serde_json::Error) -> DomainError {
    DomainError::Storage(format!("json codec error: {err}"))
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use pasting_application::{
        CaptureClipUseCase, CaptureOutcome, DeviceContext, ManageItemsUseCase,
        SearchHistoryUseCase, SyncService, SyncTransport,
    };
    use pasting_domain::ports::{Clock, HistoryFilter};
    use pasting_domain::{ClipKind, PrivacyPolicy, RawClipboardCapture, SourceApp};
    use pasting_protocol::{
        PullDeltasRequest, PullDeltasResponse, PushDeltasRequest, PushDeltasResponse,
        SyncDeltaRecord,
    };

    use super::*;
    use crate::{DerivedKeyBundle, FsBlobStore, XChaCha20Crypto};

    struct FixedClock(Mutex<DateTime<Utc>>);
    impl FixedClock {
        fn new() -> Self {
            Self(Mutex::new(Utc::now()))
        }
        fn advance_secs(&self, secs: i64) {
            let mut dt = self.0.lock().unwrap();
            *dt += chrono::Duration::seconds(secs);
        }
    }
    impl Clock for FixedClock {
        fn now(&self) -> DateTime<Utc> {
            *self.0.lock().unwrap()
        }
    }

    struct InMemorySyncServer {
        log: Mutex<Vec<SyncDeltaRecord>>,
    }

    impl InMemorySyncServer {
        fn new() -> Self {
            Self {
                log: Mutex::new(Vec::new()),
            }
        }
    }

    impl SyncTransport for InMemorySyncServer {
        fn push_deltas(&self, req: PushDeltasRequest) -> DomainResult<PushDeltasResponse> {
            let mut log = self.log.lock().unwrap();
            let count = req.deltas.len();
            for mut delta in req.deltas {
                let next_seq = (log.len() as u64) + 1;
                delta.sync_seq = next_seq;
                log.push(delta);
            }
            Ok(PushDeltasResponse {
                accepted_count: count,
                latest_sync_seq: log.len() as u64,
            })
        }

        fn pull_deltas(&self, req: PullDeltasRequest) -> DomainResult<PullDeltasResponse> {
            let log = self.log.lock().unwrap();
            let matching: Vec<SyncDeltaRecord> = log
                .iter()
                .filter(|d| d.sync_seq > req.since_seq)
                .take(req.limit)
                .cloned()
                .collect();
            let next_cursor = matching
                .last()
                .map_or(req.since_seq, |last| last.sync_seq);
            let has_more = log.len() as u64 > next_cursor;
            Ok(PullDeltasResponse {
                deltas: matching,
                next_cursor,
                has_more,
            })
        }
    }

    #[test]
    fn capture_dedup_search_and_collections() {
        let dir_a = tempfile::tempdir().unwrap();
        let store_a = Arc::new(SqliteStore::open_in_memory().unwrap());
        let blobs_a = Arc::new(FsBlobStore::open(dir_a.path()).unwrap());
        let clock = Arc::new(FixedClock::new());
        let dev_a = DeviceId::new("macbook-pro").unwrap();

        let capture_a = CaptureClipUseCase::new(
            store_a.clone(),
            blobs_a,
            store_a.clone(),
            clock.clone(),
            DeviceContext {
                device_id: dev_a.clone(),
                device_name: "MacBook Pro".into(),
            },
            PrivacyPolicy::default(),
        );
        let manage_a = ManageItemsUseCase::new(
            store_a.clone(),
            store_a.clone(),
            store_a.clone(),
            clock.clone(),
            dev_a,
        );

        let outcome1 = capture_a
            .execute(RawClipboardCapture {
                plain_text: Some("pub async fn sync_deltas(&self) -> Result<()> {}".into()),
                rich_bytes: None,
                image_png: None,
                files: vec![],
                source_app: Some(SourceApp {
                    bundle_id: "dev.zed.Zed".into(),
                    display_name: "Zed".into(),
                    icon_blob_id: None,
                    accent_hex: Some("#3B82F6".into()),
                }),
                pasteboard_markers: vec![],
            })
            .unwrap();
        let CaptureOutcome::Captured(code_item) = outcome1 else {
            panic!("expected Captured");
        };
        assert_eq!(code_item.kind(), ClipKind::Code);

        clock.advance_secs(10);
        let outcome2 = capture_a
            .execute(RawClipboardCapture {
                plain_text: Some("pub async fn sync_deltas(&self) -> Result<()> {}".into()),
                rich_bytes: None,
                image_png: None,
                files: vec![],
                source_app: None,
                pasteboard_markers: vec![],
            })
            .unwrap();
        assert!(matches!(outcome2, CaptureOutcome::Deduplicated(i) if i.id == code_item.id));

        let commands_col = manage_a
            .create_collection("Commands", "#6366F1", 1)
            .unwrap();
        manage_a
            .assign_collection(code_item.id, commands_col.id)
            .unwrap();

        let search_a = SearchHistoryUseCase::new(store_a);
        let found = search_a
            .execute(&HistoryFilter {
                query: Some("sync_del".into()),
                collection_id: Some(commands_col.id),
                ..HistoryFilter::recent(20)
            })
            .unwrap();
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].id, code_item.id);
    }

    #[test]
    fn e2ee_two_device_sync_round_trip() {
        let dir_a = tempfile::tempdir().unwrap();
        let store_a = Arc::new(SqliteStore::open_in_memory().unwrap());
        let store_b = Arc::new(SqliteStore::open_in_memory().unwrap());
        let blobs_a = Arc::new(FsBlobStore::open(dir_a.path()).unwrap());
        let clock = Arc::new(FixedClock::new());
        let dev_a = DeviceId::new("macbook-pro").unwrap();
        let dev_b = DeviceId::new("iphone-16").unwrap();

        let capture_a = CaptureClipUseCase::new(
            store_a.clone(),
            blobs_a,
            store_a.clone(),
            clock,
            DeviceContext {
                device_id: dev_a.clone(),
                device_name: "MacBook Pro".into(),
            },
            PrivacyPolicy::default(),
        );

        let CaptureOutcome::Captured(code_item) = capture_a
            .execute(RawClipboardCapture {
                plain_text: Some("pub async fn sync_deltas(&self) -> Result<()> {}".into()),
                rich_bytes: None,
                image_png: None,
                files: vec![],
                source_app: Some(SourceApp {
                    bundle_id: "dev.zed.Zed".into(),
                    display_name: "Zed".into(),
                    icon_blob_id: None,
                    accent_hex: Some("#3B82F6".into()),
                }),
                pasteboard_markers: vec![],
            })
            .unwrap()
        else {
            panic!("expected Captured");
        };

        let bundle = DerivedKeyBundle::from_passphrase(
            b"my-super-secret-passphrase",
            b"0123456789abcdef_salt",
        )
        .unwrap();
        let crypto = Arc::new(XChaCha20Crypto::new("k1", bundle.payload_key));
        let server = Arc::new(InMemorySyncServer::new());

        let sync_a = SyncService::new(
            "user-1",
            dev_a,
            store_a.clone(),
            store_a.clone(),
            store_a.clone(),
            crypto.clone(),
            server.clone(),
        );
        let sync_b = SyncService::new(
            "user-1",
            dev_b,
            store_b.clone(),
            store_b.clone(),
            store_b.clone(),
            crypto,
            server.clone(),
        );

        let report_a = sync_a.sync_once(50).unwrap();
        assert_eq!(report_a.pushed, 1);

        // Server never observes plaintext
        let server_log = server.log.lock().unwrap();
        for record in server_log.iter() {
            let as_lossy = String::from_utf8_lossy(&record.envelope.ciphertext);
            assert!(!as_lossy.contains("sync_deltas"));
        }
        drop(server_log);

        let report_b = sync_b.sync_once(50).unwrap();
        assert_eq!(report_b.merged, 1);

        let search_b = SearchHistoryUseCase::new(store_b);
        let synced_items = search_b.execute(&HistoryFilter::recent(20)).unwrap();
        assert_eq!(synced_items.len(), 1);
        assert_eq!(synced_items[0].id, code_item.id);
        assert_eq!(
            synced_items[0].source_app.as_ref().unwrap().display_name,
            "Zed"
        );
    }
}
