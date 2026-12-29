-- #92: per-paired-device feature permissions (bitmask of capability bits).
-- Metadata only; no secrets, keys, or content are stored here.
CREATE TABLE IF NOT EXISTS device_permissions (
    fingerprint_hex     TEXT PRIMARY KEY,
    permissions_mask    INTEGER NOT NULL DEFAULT 5
);
