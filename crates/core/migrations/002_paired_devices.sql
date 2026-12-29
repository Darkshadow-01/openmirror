-- #91: paired LAN device registry + local session history.
-- Metadata only: peer public keys stay in the OS keychain
-- (`discovery::pairing`); no private keys, session keys, or clipboard text
-- are ever written here. #101 adds the protocol #100 video quality prefs.
CREATE TABLE IF NOT EXISTS paired_devices (
    fingerprint_hex         TEXT PRIMARY KEY,
    nickname                TEXT NOT NULL,
    platform                TEXT NOT NULL,
    created_at              INTEGER NOT NULL,
    last_seen_at            INTEGER NOT NULL,
    preferred_codec         TEXT NOT NULL DEFAULT 'h264',
    preferred_max_size      INTEGER NOT NULL DEFAULT 0,
    preferred_max_fps       INTEGER NOT NULL DEFAULT 60,
    preferred_bitrate_kbps  INTEGER NOT NULL DEFAULT 16000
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
