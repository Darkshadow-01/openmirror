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
    ('default_scale_mode', '"fit"', 0);
