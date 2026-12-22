-- #91: paired LAN device registry + local session history.
-- Metadata only: peer public keys stay in the OS keychain
-- (`discovery::pairing`); no private keys, session keys, or clipboard text
-- are ever written here.
CREATE TABLE IF NOT EXISTS paired_devices (
    fingerprint_hex         TEXT PRIMARY KEY,
    nickname                TEXT NOT NULL,
    platform                TEXT NOT NULL,
    created_at              INTEGER NOT NULL,
    last_seen_at            INTEGER NOT NULL,
    preferred_resolution    TEXT NOT NULL DEFAULT 'auto',
    preferred_bitrate_kbps  INTEGER NOT NULL DEFAULT 0,
    preferred_codec         TEXT NOT NULL DEFAULT 'h264'
);

CREATE TABLE IF NOT EXISTS session_history (
    id                  INTEGER PRIMARY KEY AUTOINCREMENT,
    device_id           TEXT NOT NULL,
    transport           TEXT NOT NULL,
    started_at          INTEGER NOT NULL,
    ended_at            INTEGER,
    disconnect_reason   TEXT
);

CREATE INDEX IF NOT EXISTS idx_session_history_device
    ON session_history(device_id, started_at DESC);
