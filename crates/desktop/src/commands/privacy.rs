// Privacy settings + retention enforcement (G3, Mirror View plan §11).
//
// The retention window lives in SQLite `app_settings` — a single authority
// the sweep and the Privacy tab both read — NOT in the frontend's localStorage
// prefs (retention must not be editable from the renderer alone). `0` = keep
// forever. Enforcement runs at startup, hourly, and immediately when the
// setting changes.

use std::path::Path;
use std::sync::Arc;

use tauri::State;

use super::DatabaseState;

/// `app_settings` key for the retention window in days (0 = forever).
const RETENTION_DAYS_KEY: &str = "retention_days";
/// Default retention (G3 decision — the PRD specifies no number): 30 days.
const DEFAULT_RETENTION_DAYS: u32 = 30;

/// Allowed retention windows (days); 0 = never delete.
fn is_valid_retention_days(days: u32) -> bool {
    matches!(days, 0 | 7 | 30 | 90)
}

/// Parse the stored setting.
/// - `None` (fresh install, never set): the default window.
/// - Present but invalid (hand-edited or corrupt row): `0` = forever. A
///   garbage value must never be the reason data gets deleted — we only ever
///   *write* allowlisted values, so anything else means "can't trust it,
///   keep everything". The UI stays honest: it falls back to showing the
///   default until the user re-picks a window.
fn retention_days_from_setting(raw: Option<&str>) -> u32 {
    match raw {
        None => DEFAULT_RETENTION_DAYS,
        Some(v) => v
            .parse()
            .ok()
            .filter(|d| is_valid_retention_days(*d))
            .unwrap_or(0),
    }
}

fn now_unix() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

/// Current retention window in days (0 = forever).
#[tauri::command]
#[specta::specta]
pub async fn get_retention_days(state: State<'_, Arc<DatabaseState>>) -> Result<u32, String> {
    let db_guard = state.db.lock().await;
    let Some(db) = db_guard.as_ref() else {
        return Ok(DEFAULT_RETENTION_DAYS);
    };
    let raw = db
        .get_setting(RETENTION_DAYS_KEY)
        .map_err(|e| e.to_string())?;
    Ok(retention_days_from_setting(raw.as_deref()))
}

/// Set the retention window (validated: 0/7/30/90) and apply it immediately.
#[tauri::command]
#[specta::specta]
pub async fn set_retention_days(
    state: State<'_, Arc<DatabaseState>>,
    days: u32,
) -> Result<(), String> {
    if !is_valid_retention_days(days) {
        return Err(format!(
            "invalid retention_days {days} (allowed: 0, 7, 30, 90)"
        ));
    }
    {
        let db_guard = state.db.lock().await;
        let db = db_guard.as_ref().ok_or("database not ready")?;
        db.set_setting(RETENTION_DAYS_KEY, &days.to_string())
            .map_err(|e| e.to_string())?;
    }
    // Immediate effect — don't wait for the next hourly tick.
    run_retention_sweep(&state, &recordings_dir()).await;
    Ok(())
}

/// Manual deletion (Privacy settings): remove ALL session history, returning
/// the number of rows deleted. The device registry and
/// non-session notifications are not touched. `u32` (not `usize`) so the TS
/// binding is a plain number.
#[tauri::command]
#[specta::specta]
pub async fn clear_session_history(state: State<'_, Arc<DatabaseState>>) -> Result<u32, String> {
    let db_guard = state.db.lock().await;
    let db = db_guard.as_ref().ok_or("database not ready")?;
    let removed = db.clear_all_sessions().map_err(|e| e.to_string())?;
    tracing::info!("[privacy] cleared {removed} session history rows");
    Ok(removed as u32)
}

// ── G4: inactivity auto-pause (opt-in — default OFF, council decision) ──────

/// `app_settings` key for the inactivity auto-pause window in minutes
/// (0 = off). Default is OFF by explicit council decision: security wanted
/// default-on; the live-window promise (HF) + persona E's opt-in won.
const AUTO_PAUSE_MINUTES_KEY: &str = "auto_pause_minutes";
/// Default: disabled.
const DEFAULT_AUTO_PAUSE_MINUTES: u32 = 0;

/// Allowed auto-pause windows (minutes); 0 = disabled.
fn is_valid_auto_pause_minutes(minutes: u32) -> bool {
    matches!(minutes, 0 | 1 | 5 | 15)
}

/// Parse the stored setting. Absent (fresh install) or corrupt → 0 = OFF.
/// Fail-safe direction for a *session-disrupting* feature is "don't
/// disrupt": a garbage value must never pause someone's live session.
fn auto_pause_minutes_from_setting(raw: Option<&str>) -> u32 {
    let parsed = raw
        .and_then(|v| v.parse().ok())
        .filter(|m| is_valid_auto_pause_minutes(*m));
    if raw.is_some() && parsed.is_none() {
        // Fail-safe is OFF (never auto-activate a session-disrupting feature),
        // but a silently disarmed privacy control deserves a log line.
        tracing::warn!("[privacy] invalid {AUTO_PAUSE_MINUTES_KEY}={raw:?} — falling back to off");
    }
    parsed.unwrap_or(DEFAULT_AUTO_PAUSE_MINUTES)
}

/// Inactivity auto-pause window in minutes (0 = off). Read by SessionView at
/// mount; a change applies from the next session.
#[tauri::command]
#[specta::specta]
pub async fn get_auto_pause_minutes(state: State<'_, Arc<DatabaseState>>) -> Result<u32, String> {
    let db_guard = state.db.lock().await;
    let Some(db) = db_guard.as_ref() else {
        return Ok(DEFAULT_AUTO_PAUSE_MINUTES);
    };
    let raw = db
        .get_setting(AUTO_PAUSE_MINUTES_KEY)
        .map_err(|e| e.to_string())?;
    Ok(auto_pause_minutes_from_setting(raw.as_deref()))
}

/// Set the inactivity auto-pause window (validated: 0/1/5/15).
#[tauri::command]
#[specta::specta]
pub async fn set_auto_pause_minutes(
    state: State<'_, Arc<DatabaseState>>,
    minutes: u32,
) -> Result<(), String> {
    if !is_valid_auto_pause_minutes(minutes) {
        return Err(format!(
            "invalid auto_pause_minutes {minutes} (allowed: 0, 1, 5, 15)"
        ));
    }
    let db_guard = state.db.lock().await;
    let db = db_guard.as_ref().ok_or("database not ready")?;
    db.set_setting(AUTO_PAUSE_MINUTES_KEY, &minutes.to_string())
        .map_err(|e| e.to_string())
}

// ── Scorecard privacy items: control-events audit + crash-reporter consent ──
// Both consent flags live in SQLite `app_settings` — single source of truth.
// (`controlEventsLogging` used to sit unused in the renderer's localStorage;
// a privacy flag must not live where the renderer can write it alone.)

/// `app_settings` keys. `control_events_logging` is seeded `'false'` in
/// `001_init.sql`; `crash_reporting_enabled` is absent-until-set (off).
const CONTROL_EVENTS_LOGGING_KEY: &str = "control_events_logging";
const CRASH_REPORTING_ENABLED_KEY: &str = "crash_reporting_enabled";

/// Parse a stored boolean consent flag: only the exact string `"true"` is
/// on — absent, corrupt, or unreadable all fail safe to OFF (an opt-in must
/// be explicit, never defaulted).
fn consent_flag_from_setting(raw: Option<&str>) -> bool {
    matches!(raw, Some("true"))
}

/// Opt-in control-event audit logging (scorecard: `control_events` with
/// default-off opt-in). Read by the Privacy tab; the input commands gate on
/// the cached `DatabaseState::control_events_enabled` flag instead of
/// querying per event.
#[tauri::command]
#[specta::specta]
pub async fn get_control_events_logging(
    state: State<'_, Arc<DatabaseState>>,
) -> Result<bool, String> {
    let db_guard = state.db.lock().await;
    let Some(db) = db_guard.as_ref() else {
        return Ok(false);
    };
    let raw = db
        .get_setting(CONTROL_EVENTS_LOGGING_KEY)
        .map_err(|e| e.to_string())?;
    Ok(consent_flag_from_setting(raw.as_deref()))
}

/// Set the control-events opt-in and refresh the input-path cache.
#[tauri::command]
#[specta::specta]
pub async fn set_control_events_logging(
    state: State<'_, Arc<DatabaseState>>,
    enabled: bool,
) -> Result<(), String> {
    {
        let db_guard = state.db.lock().await;
        let db = db_guard.as_ref().ok_or("database not ready")?;
        db.set_setting(
            CONTROL_EVENTS_LOGGING_KEY,
            if enabled { "true" } else { "false" },
        )
        .map_err(|e| e.to_string())?;
    }
    state
        .control_events_enabled
        .store(enabled, std::sync::atomic::Ordering::Relaxed);
    Ok(())
}

/// Crash-reporter consent (scorecard: crash-reporter opt-in gate). OFF by
/// default; `run()` only initializes the reporter when the build includes
/// the `crash-report` feature AND this flag reads `true`.
#[tauri::command]
#[specta::specta]
pub async fn get_crash_reporting_enabled(
    state: State<'_, Arc<DatabaseState>>,
) -> Result<bool, String> {
    let db_guard = state.db.lock().await;
    let Some(db) = db_guard.as_ref() else {
        return Ok(false);
    };
    let raw = db
        .get_setting(CRASH_REPORTING_ENABLED_KEY)
        .map_err(|e| e.to_string())?;
    Ok(consent_flag_from_setting(raw.as_deref()))
}

/// Set crash-reporter consent. Turning it ON takes effect at next launch —
/// the reporter is initialized once, at startup, before any window exists
/// to ask in. Turning it OFF applies IMMEDIATELY: the live client is
/// unbound in this same command, so revocation closes the "keeps sending
/// until restart" gap (privacy reviewer 🟡2 — explicit opt-in must hold at
/// every moment, not just at boot).
#[tauri::command]
#[specta::specta]
pub async fn set_crash_reporting_enabled(
    state: State<'_, Arc<DatabaseState>>,
    enabled: bool,
) -> Result<(), String> {
    let db_guard = state.db.lock().await;
    let db = db_guard.as_ref().ok_or("database not ready")?;
    db.set_setting(
        CRASH_REPORTING_ENABLED_KEY,
        if enabled { "true" } else { "false" },
    )
    .map_err(|e| e.to_string())?;
    #[cfg(feature = "crash-report")]
    if !enabled {
        // Detach the process-wide client — no further event can leave after
        // this write (safe when the reporter never started: binding None on
        // an unbound hub is a no-op).
        sentry::Hub::with(|hub| hub.bind_client(None));
    }
    Ok(())
}

/// Crash-reporter consent read at `run()` startup, before any Tauri state
/// exists: open `app.db` READ-ONLY, read the flag, fail safe to OFF on any
/// problem (telemetry without explicit opt-in is forbidden — AGENTS.md).
#[cfg(feature = "crash-report")]
pub fn crash_reporting_enabled_from_disk() -> bool {
    let path = dirs::data_local_dir()
        .unwrap_or_else(|| std::path::PathBuf::from("."))
        .join("openmirror")
        .join("app.db");
    openmirror_core::storage::Database::open_read_only(path)
        .ok()
        .and_then(|db| db.get_setting(CRASH_REPORTING_ENABLED_KEY).ok().flatten())
        .is_some_and(|v| v == "true")
}

/// One retention pass (G3): session rows outside the window, then legacy
/// recordings in `recordings_dir` outside the window. Called at startup,
/// hourly, and when the retention setting changes. `0` (forever) skips both.
///
/// The file sweep outlived the recording feature (Track C): OpenMirror no
/// longer writes mp4s, but `<data>/openmirror/recordings/` may hold legacy
/// files from older versions, and the privacy policy still promises
/// retention-driven deletion — so the sweep always runs (§7.4).
///
/// `recordings_dir` is a parameter so tests can point the pass at a tempdir
/// instead of the real recordings directory.
pub async fn run_retention_sweep(db_state: &Arc<DatabaseState>, recordings_dir: &Path) {
    let cutoff = {
        let db_guard = db_state.db.lock().await;
        let Some(db) = db_guard.as_ref() else { return };
        let raw = match db.get_setting(RETENTION_DAYS_KEY) {
            Ok(v) => v,
            Err(e) => {
                tracing::warn!("[privacy] retention setting unreadable: {e}");
                return;
            }
        };
        let days = retention_days_from_setting(raw.as_deref());
        if days == 0 {
            return; // keep forever
        }
        let cutoff = now_unix() - i64::from(days) * 86_400;
        match db.prune_sessions(cutoff) {
            Ok(n) if n > 0 => {
                tracing::info!("[privacy] retention: pruned {n} session rows (> {days}d)");
            }
            Ok(_) => {}
            Err(e) => tracing::warn!("[privacy] session prune failed: {e}"),
        }
        cutoff
    }; // db lock released before file IO

    match sweep_recordings(recordings_dir, cutoff) {
        Ok(n) if n > 0 => {
            tracing::info!("[privacy] retention: deleted {n} expired recordings");
        }
        Ok(_) => {}
        Err(e) => tracing::warn!("[privacy] recording sweep failed: {e}"),
    }
}

/// App recordings directory (G3): where the (now-removed) recording feature
/// wrote mp4s. Kept so the retention sweep can find and delete legacy files.
pub fn recordings_dir() -> std::path::PathBuf {
    dirs::data_local_dir()
        .unwrap_or_else(|| std::path::PathBuf::from("."))
        .join("openmirror")
        .join("recordings")
}

/// G3 retention clock: delete `*.mp4` (case-insensitive) in `dir` last modified
/// strictly before `cutoff` (unix seconds). Returns files removed. A missing
/// directory or an uncomputable mtime keeps data (fail-safe — never delete on
/// doubt).
fn sweep_recordings(dir: &Path, cutoff: i64) -> std::io::Result<usize> {
    use std::time::UNIX_EPOCH;

    if !dir.exists() {
        return Ok(0);
    }

    let mut removed = 0usize;
    for entry in std::fs::read_dir(dir)? {
        let entry = entry?;
        let path = entry.path();
        // G3 💭 closed: match case-insensitively — the frontend wrote
        // lowercase, but a hand-renamed `.MP4` must not escape retention.
        if !path
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("mp4"))
        {
            continue;
        }
        let Ok(meta) = entry.metadata() else { continue };
        if !meta.is_file() {
            continue; // a directory named *.mp4 is not a recording
        }
        let Ok(modified) = meta.modified() else {
            continue;
        };
        let Ok(epoch) = modified.duration_since(UNIX_EPOCH) else {
            continue;
        };
        if (epoch.as_secs() as i64) < cutoff {
            // One unremovable file (open handle, racing sweep, permissions)
            // must not abort the whole pass — log and continue, retention
            // still applies to every other expired file.
            match std::fs::remove_file(&path) {
                Ok(()) => removed += 1,
                Err(e) => tracing::warn!(
                    "[recording] retention: could not delete {}: {e}",
                    path.display()
                ),
            }
        }
    }
    Ok(removed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use openmirror_core::storage::sessions::MirrorSession;
    use openmirror_core::storage::Database;

    #[test]
    fn retention_setting_parse_is_fail_safe() {
        // Fresh install: default window.
        assert_eq!(retention_days_from_setting(None), DEFAULT_RETENTION_DAYS);
        // Valid windows pass through, including "forever".
        assert_eq!(retention_days_from_setting(Some("7")), 7);
        assert_eq!(retention_days_from_setting(Some("0")), 0);
        // Present-but-garbage (hand-edited/corrupt row): keep everything.
        // A corrupt value must never be the reason data is deleted — even if
        // the user had chosen a shorter window before the row went bad.
        assert_eq!(retention_days_from_setting(Some("banana")), 0);
        assert_eq!(retention_days_from_setting(Some("13")), 0);
    }

    #[test]
    fn allowed_windows_are_exactly_zero_seven_thirty_ninety() {
        for d in [0, 7, 30, 90] {
            assert!(is_valid_retention_days(d), "{d} must be allowed");
        }
        for d in [1, 13, 365, u32::MAX] {
            assert!(!is_valid_retention_days(d), "{d} must be rejected");
        }
    }

    fn sess(id: &str, started_at: i64) -> MirrorSession {
        MirrorSession {
            id: id.to_string(),
            started_at,
            ended_at: None,
            device_id: "device-1".to_string(),
            transport: "usb".to_string(),
            control_mode: "full".to_string(),
            platform: "android".to_string(),
            session_key_fp: String::new(),
            encryption_algo: String::new(),
            kex_algo: String::new(),
            codec: None,
            avg_latency_ms: None,
            p95_latency_ms: None,
            peak_bitrate_kbps: None,
            avg_bitrate_kbps: None,
            bytes_received: 0,
            bytes_sent: 0,
            frames_received: 0,
            frames_dropped: 0,
            disconnect_reason: None,
            error_message: None,
        }
    }

    fn age_file(path: &Path, age_secs: u64) {
        std::fs::write(path, b"x").unwrap();
        let f = std::fs::File::options().write(true).open(path).unwrap();
        f.set_modified(std::time::SystemTime::now() - std::time::Duration::from_secs(age_secs))
            .unwrap();
    }

    async fn seed_db(db_state: &DatabaseState, dir: &Path) {
        let mut guard = db_state.db.lock().await;
        *guard = Some(Database::new(dir.join("app.db")).unwrap());
    }

    #[tokio::test]
    async fn sweep_prunes_expired_data_and_respects_forever() {
        let tmp = tempfile::tempdir().unwrap();
        let recordings = tmp.path().join("recordings");
        std::fs::create_dir_all(&recordings).unwrap();

        let db_state = Arc::new(DatabaseState::new());
        seed_db(&db_state, tmp.path()).await;

        // 7-day window; one ancient row, one fresh row, one aged recording.
        {
            let guard = db_state.db.lock().await;
            let db = guard.as_ref().unwrap();
            db.insert_session(&sess("old", 100)).unwrap();
            db.insert_session(&sess("new", now_unix() - 60)).unwrap();
            db.set_setting(RETENTION_DAYS_KEY, "7").unwrap();
        }
        let aged_mp4 = recordings.join("aged.mp4");
        age_file(&aged_mp4, 40 * 86_400);

        // Pass 1: window prunes the ancient row and the aged recording.
        run_retention_sweep(&db_state, &recordings).await;
        {
            let guard = db_state.db.lock().await;
            let db = guard.as_ref().unwrap();
            let rows = db.list_sessions(None).unwrap();
            assert_eq!(rows.len(), 1, "ancient row pruned, fresh row kept");
            assert_eq!(rows[0].id, "new");
        }
        assert!(!aged_mp4.exists(), "aged recording swept");

        // Pass 2: forever (0) — reseed an ancient row, nothing is deleted.
        {
            let guard = db_state.db.lock().await;
            let db = guard.as_ref().unwrap();
            db.insert_session(&sess("ancient", 100)).unwrap();
            db.set_setting(RETENTION_DAYS_KEY, "0").unwrap();
        }
        run_retention_sweep(&db_state, &recordings).await;
        {
            let guard = db_state.db.lock().await;
            let db = guard.as_ref().unwrap();
            let rows = db.list_sessions(None).unwrap();
            assert!(
                rows.iter().any(|s| s.id == "ancient"),
                "forever must keep the ancient row"
            );
        }
    }

    #[test]
    fn sweep_deletes_only_expired_mp4s() {
        let dir = tempfile::tempdir().unwrap();
        let old = dir.path().join("old.mp4");
        let fresh = dir.path().join("fresh.mp4");
        let note = dir.path().join("notes.txt");
        std::fs::write(&old, b"x").unwrap();
        std::fs::write(&fresh, b"x").unwrap();
        std::fs::write(&note, b"x").unwrap();

        // Age `old` 40 days; leave everything else fresh.
        age_file(&old, 40 * 86_400);

        let cutoff = (std::time::SystemTime::now() - std::time::Duration::from_secs(30 * 86_400))
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_secs() as i64;

        let removed = sweep_recordings(dir.path(), cutoff).unwrap();
        assert_eq!(removed, 1, "exactly the expired mp4 is swept");
        assert!(!old.exists(), "expired recording must be deleted");
        assert!(fresh.exists(), "fresh recording kept");
        assert!(note.exists(), "non-mp4 files are never swept");

        // Sweep before the first recording ever created the dir: no-op, not an error.
        assert_eq!(
            sweep_recordings(&dir.path().join("nope"), cutoff).unwrap(),
            0
        );
    }

    #[cfg(unix)]
    #[test]
    fn sweep_skips_directories_named_like_mp4s() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("folder.mp4");
        std::fs::create_dir(&folder).unwrap();
        std::fs::write(folder.join("inner.txt"), b"x").unwrap();

        // Age the directory itself past the cutoff (a dir fd accepts
        // set_modified on unix) — if the sweep treated it as a recording it
        // would try to remove_file a directory and fail the entry.
        let f = std::fs::File::open(&folder).unwrap();
        f.set_modified(std::time::SystemTime::now() - std::time::Duration::from_secs(40 * 86_400))
            .unwrap();

        let cutoff = (std::time::SystemTime::now() - std::time::Duration::from_secs(30 * 86_400))
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_secs() as i64;

        let removed = sweep_recordings(dir.path(), cutoff).unwrap();
        assert_eq!(removed, 0, "directories are never swept");
        assert!(folder.exists(), "directory named *.mp4 must survive");
    }

    #[test]
    fn sweep_matches_extension_case_insensitively() {
        // G3 💭 closed: a hand-renamed `OLD.MP4` is still a recording.
        let dir = tempfile::tempdir().unwrap();
        let upper = dir.path().join("OLD.MP4");
        age_file(&upper, 40 * 86_400);

        let cutoff = (std::time::SystemTime::now() - std::time::Duration::from_secs(30 * 86_400))
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_secs() as i64;

        let removed = sweep_recordings(dir.path(), cutoff).unwrap();
        assert_eq!(removed, 1, "an aged .MP4 must be swept too");
        assert!(!upper.exists());
    }

    #[test]
    fn auto_pause_setting_is_off_unless_explicitly_valid() {
        // Fresh install (absent key) = OFF — G4 is opt-in by council decision.
        assert_eq!(auto_pause_minutes_from_setting(None), 0);
        // In-set values round-trip.
        for m in ["0", "1", "5", "15"] {
            assert_eq!(
                auto_pause_minutes_from_setting(Some(m)),
                m.parse::<u32>().unwrap()
            );
        }
        // Corrupt or out-of-set → OFF: for a session-disrupting feature the
        // fail-safe direction is "don't disrupt".
        for bad in ["banana", "2", "30", ""] {
            assert_eq!(auto_pause_minutes_from_setting(Some(bad)), 0, "{bad}");
        }
        for m in [0, 1, 5, 15] {
            assert!(is_valid_auto_pause_minutes(m), "{m}");
        }
        for m in [2, 3, 30, u32::MAX] {
            assert!(!is_valid_auto_pause_minutes(m), "{m}");
        }
    }

    #[test]
    fn consent_flags_fail_safe_to_off() {
        // Scorecard: crash-reporter + control-events opt-ins — only the exact
        // string "true" is on; absent (fresh install), corrupt, or empty all
        // read as OFF. Telemetry without explicit opt-in is forbidden.
        assert!(consent_flag_from_setting(Some("true")));
        for bad in [None, Some("false"), Some("junk"), Some(""), Some("1")] {
            assert!(!consent_flag_from_setting(bad), "{bad:?} must read as OFF");
        }
    }
}
