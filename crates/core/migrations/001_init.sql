CREATE TABLE IF NOT EXISTS app_settings (
    key             TEXT PRIMARY KEY,
    value           TEXT NOT NULL,
    updated_at      INTEGER NOT NULL
);

INSERT OR IGNORE INTO app_settings VALUES
    ('theme_preference', '"system"', 0),
    ('auto_connect_usb', 'true', 0),
    ('require_sas_verification', 'false', 0),
    ('default_scale_mode', '"fit"', 0);
