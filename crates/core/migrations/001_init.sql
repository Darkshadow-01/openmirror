-- Pre-cleanup legacy tables unused by the current app; intentionally dropped on
-- init so old installs do not keep orphaned tables.
DROP TABLE IF EXISTS notifications;
DROP TABLE IF EXISTS control_events;
DROP TABLE IF EXISTS mirror_sessions;
DROP TABLE IF EXISTS devices;
DROP TABLE IF EXISTS key_pairs;
DROP TABLE IF EXISTS users;

CREATE TABLE IF NOT EXISTS app_settings (
    key             TEXT PRIMARY KEY,
    value           TEXT NOT NULL,
    updated_at      INTEGER NOT NULL
);

INSERT OR IGNORE INTO app_settings VALUES
    ('theme_preference', '"system"', 0),
    ('auto_connect_usb', 'true', 0),
    ('default_scale_mode', '"fit"', 0),
    ('audio_forwarding', 'false', 0),
    ('audio_muted', 'false', 0),
    ('audio_volume', '80', 0),
    ('audio_output_device', '""', 0),
    ('max_bitrate_kbps', '16000', 0);

-- Phase 2c (#65): saved LAN endpoints. Discovery metadata only — peer public
-- keys are pinned in the OS keychain, never here.
CREATE TABLE IF NOT EXISTS lan_endpoints (
    fingerprint_hex TEXT PRIMARY KEY,
    label           TEXT NOT NULL,
    platform        TEXT NOT NULL,
    capabilities    INTEGER NOT NULL,
    host            TEXT NOT NULL,
    port            INTEGER NOT NULL,
    last_seen_at    INTEGER NOT NULL
);
