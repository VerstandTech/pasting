CREATE TABLE IF NOT EXISTS users (
    id            UUID PRIMARY KEY,
    email         TEXT NOT NULL UNIQUE,
    last_sync_seq BIGINT NOT NULL DEFAULT 0,
    created_at    TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

CREATE TABLE IF NOT EXISTS devices (
    user_id     UUID NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    device_id   TEXT NOT NULL,
    device_name TEXT NOT NULL,
    platform    TEXT NOT NULL,
    revoked_at  TIMESTAMPTZ,
    created_at  TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    PRIMARY KEY (user_id, device_id)
);

CREATE TABLE IF NOT EXISTS sync_deltas (
    user_id       UUID NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    sync_seq      BIGINT NOT NULL,
    entity_kind   TEXT NOT NULL,
    entity_id     TEXT NOT NULL,
    operation     TEXT NOT NULL,
    hlc_wall_ms   BIGINT NOT NULL,
    hlc_logical   BIGINT NOT NULL,
    hlc_device_id TEXT NOT NULL,
    envelope_json JSONB NOT NULL,
    created_at    TIMESTAMPTZ NOT NULL,
    PRIMARY KEY (user_id, sync_seq)
);

CREATE TABLE IF NOT EXISTS user_blobs (
    user_id    UUID NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    blob_id    TEXT NOT NULL,
    size_bytes BIGINT NOT NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    PRIMARY KEY (user_id, blob_id)
);
