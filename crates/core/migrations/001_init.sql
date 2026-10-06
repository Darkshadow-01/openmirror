CREATE TABLE IF NOT EXISTS users (
    id              TEXT PRIMARY KEY,
    created_at      INTEGER NOT NULL,
    updated_at      INTEGER NOT NULL,
    display_name    TEXT,
    avatar_url      TEXT,
    cloud_user_id   TEXT UNIQUE,
    telemetry_opted_in INTEGER NOT NULL DEFAULT 0,
    theme_preference TEXT NOT NULL DEFAULT 'system',
    onboarding_completed INTEGER NOT NULL DEFAULT 0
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
    pubkey_fp       TEXT,
    preferred_resolution TEXT NOT NULL DEFAULT 'auto',
    preferred_bitrate_kbps INTEGER NOT NULL DEFAULT 0,
    preferred_codec TEXT NOT NULL DEFAULT 'h264',
    notes           TEXT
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
    encryption_algo TEXT NOT NULL DEFAULT 'chacha20poly1305',
    kex_algo        TEXT NOT NULL DEFAULT 'x25519',
    codec           TEXT,
    avg_latency_ms  REAL,
    p95_latency_ms  REAL,
    peak_bitrate_kbps INTEGER,
    avg_bitrate_kbps REAL,
    bytes_received  INTEGER NOT NULL DEFAULT 0,
    bytes_sent      INTEGER NOT NULL DEFAULT 0,
    frames_received INTEGER NOT NULL DEFAULT 0,
    frames_dropped  INTEGER NOT NULL DEFAULT 0,
    disconnect_reason TEXT,
    error_message   TEXT,
    recording_path  TEXT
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
    bip39_words     TEXT NOT NULL,
    is_active       INTEGER NOT NULL DEFAULT 1
);

CREATE TABLE IF NOT EXISTS notifications (
    id              TEXT PRIMARY KEY,
    created_at      INTEGER NOT NULL,
    read_at         INTEGER,
    dismissed_at    INTEGER,
    type            TEXT NOT NULL,
    title           TEXT NOT NULL,
    body            TEXT,
    action_url      TEXT,
    device_id       TEXT REFERENCES devices(id),
    session_id      TEXT REFERENCES mirror_sessions(id),
    severity        TEXT NOT NULL DEFAULT 'info'
);

CREATE INDEX IF NOT EXISTS idx_notifications_unread ON notifications(read_at) WHERE read_at IS NULL;
CREATE INDEX IF NOT EXISTS idx_notifications_created ON notifications(created_at DESC);

CREATE TABLE IF NOT EXISTS app_settings (
    key             TEXT PRIMARY KEY,
    value           TEXT NOT NULL,
    updated_at      INTEGER NOT NULL
);

INSERT OR IGNORE INTO app_settings VALUES
    ('wifi_discovery_enabled', 'true', 0),
    ('auto_connect_usb', 'true', 0),
    ('require_sas_verification', 'false', 0),
    ('default_scale_mode', '"fit"', 0),
    ('default_codec', '"h264"', 0),
    ('max_bitrate_kbps', '20000', 0),
    ('telemetry_endpoint', 'null', 0),
    ('control_events_logging', 'false', 0),
    ('recording_output_dir', 'null', 0);
