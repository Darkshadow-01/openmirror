CREATE TABLE IF NOT EXISTS users (
    id              TEXT PRIMARY KEY,
    created_at      INTEGER NOT NULL,
    updated_at      INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS devices (
    id              TEXT PRIMARY KEY,
    created_at      INTEGER NOT NULL,
    updated_at      INTEGER NOT NULL,
    serial          TEXT NOT NULL UNIQUE,
    platform        TEXT NOT NULL,
    display_name    TEXT,
    model           TEXT,
    manufacturer    TEXT,
    os_version      TEXT,
    last_seen_at    INTEGER,
    last_seen_transport TEXT,
    trusted         INTEGER NOT NULL DEFAULT 0,
    pubkey_fp       TEXT
);

CREATE INDEX IF NOT EXISTS idx_devices_serial ON devices(serial);
CREATE INDEX IF NOT EXISTS idx_devices_platform ON devices(platform);
CREATE INDEX IF NOT EXISTS idx_devices_last_seen ON devices(last_seen_at DESC);

CREATE TABLE IF NOT EXISTS mirror_sessions (
    id              TEXT PRIMARY KEY,
    started_at      INTEGER NOT NULL,
    ended_at        INTEGER,
    device_id       TEXT NOT NULL REFERENCES devices(id),
    transport       TEXT NOT NULL,
    control_mode    TEXT NOT NULL,
    platform        TEXT NOT NULL,
    session_key_fp  TEXT NOT NULL,
    codec           TEXT,
    bytes_received  INTEGER NOT NULL DEFAULT 0,
    bytes_sent      INTEGER NOT NULL DEFAULT 0,
    frames_received INTEGER NOT NULL DEFAULT 0,
    frames_dropped  INTEGER NOT NULL DEFAULT 0,
    disconnect_reason TEXT,
    error_message   TEXT
);

CREATE INDEX IF NOT EXISTS idx_mirror_sessions_device ON mirror_sessions(device_id);
CREATE INDEX IF NOT EXISTS idx_mirror_sessions_started ON mirror_sessions(started_at DESC);

CREATE TABLE IF NOT EXISTS control_events (
    id              INTEGER PRIMARY KEY AUTOINCREMENT,
    session_id      TEXT NOT NULL REFERENCES mirror_sessions(id),
    event_timestamp INTEGER NOT NULL,
    event_type      TEXT NOT NULL,
    x               REAL,
    y               REAL,
    x2              REAL,
    y2              REAL,
    key_code        TEXT,
    text_value      TEXT,
    metadata        TEXT
);

CREATE INDEX IF NOT EXISTS idx_control_events_session ON control_events(session_id);

CREATE TABLE IF NOT EXISTS key_pairs (
    id              TEXT PRIMARY KEY,
    created_at      INTEGER NOT NULL,
    algorithm       TEXT NOT NULL DEFAULT 'x25519',
    public_key_b64  TEXT NOT NULL,
    fingerprint     TEXT NOT NULL UNIQUE,
    is_active       INTEGER NOT NULL DEFAULT 1
);

CREATE TABLE IF NOT EXISTS app_settings (
    key             TEXT PRIMARY KEY,
    value           TEXT NOT NULL,
    updated_at      INTEGER NOT NULL
);

INSERT INTO app_settings (key, value, updated_at) VALUES
    ('control_events_logging', 'false', 0)
ON CONFLICT(key) DO NOTHING;
