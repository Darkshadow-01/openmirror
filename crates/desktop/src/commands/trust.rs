// Desktop trust-store management (G2): list and revoke TOFU-pinned peers.
//
// TrustedPeers lives in ~/.openmirror/trusted_peers (0600, "serial <hex-pubkey>"
// per line). `verify_fingerprint` adds entries after SAS confirmation; the WiFi
// connect path auto-trusts when `is_trusted(serial, pk)` matches. Revoking only
// affects FUTURE connections: the next WiFi connect falls back to full SAS
// verification, which re-pins the peer on confirmation. An already-active
// session is not torn down (its keys were established at connect time).

use tauri::State;

use crate::commands::SessionState;

/// List serials of trusted peers, sorted for stable UI ordering.
#[tauri::command]
#[specta::specta]
pub async fn list_trusted_peers() -> Result<Vec<String>, String> {
    let peers =
        openmirror_core::crypto::trusted_peers::TrustedPeers::load().map_err(|e| e.to_string())?;
    let mut serials: Vec<String> = peers.list().into_iter().map(str::to_owned).collect();
    serials.sort();
    Ok(serials)
}

/// Revoke trust for a peer. Idempotent: revoking an unknown serial succeeds.
/// The next connection to this peer requires SAS verification again.
#[tauri::command]
#[specta::specta]
pub async fn revoke_trusted_peer(
    state: State<'_, SessionState>,
    serial: String,
) -> Result<(), String> {
    revoke_from_store(&state, &serial).await
}

/// Core revocation. Lock order is `current_serial` → file → `peer_pubkey`,
/// mirroring `verify_fingerprint` (edition-2021 if-let guards hold its
/// `current_serial` lock through `trust()`/`save()`), so a concurrent verify
/// cannot resurrect the pin between the file write and the cached-key clear.
async fn revoke_from_store(session: &SessionState, serial: &str) -> Result<(), String> {
    let current = session.current_serial.lock().await;

    let mut peers =
        openmirror_core::crypto::trusted_peers::TrustedPeers::load().map_err(|e| e.to_string())?;
    peers.remove(serial).map_err(|e| e.to_string())?;

    clear_cached_peer_if_current(&current, &session.peer_pubkey, serial).await;

    tracing::info!("[trust] revoked trusted peer {serial}");
    Ok(())
}

/// If `serial` is the connected session, drop its cached peer key so a
/// re-verify from the still-open SecurityPanel can't silently re-pin the
/// just-revoked peer (`verify_fingerprint` needs `Some(pk)` to persist a
/// pin). Returns whether it cleared. Caller holds `current`.
async fn clear_cached_peer_if_current(
    current: &Option<String>,
    peer_pubkey: &tokio::sync::Mutex<Option<[u8; 32]>>,
    serial: &str,
) -> bool {
    if current.as_deref() == Some(serial) {
        *peer_pubkey.lock().await = None;
        true
    } else {
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn clears_cached_key_only_for_current_peer() {
        let session = SessionState::new();
        *session.current_serial.lock().await = Some("peer-a".to_string());
        *session.peer_pubkey.lock().await = Some([0x42; 32]);

        // Non-matching serial: cached key untouched.
        {
            let current = session.current_serial.lock().await;
            assert!(!clear_cached_peer_if_current(&current, &session.peer_pubkey, "peer-b").await);
        }
        assert!(session.peer_pubkey.lock().await.is_some());

        // Matching serial: cached key cleared.
        {
            let current = session.current_serial.lock().await;
            assert!(clear_cached_peer_if_current(&current, &session.peer_pubkey, "peer-a").await);
        }
        assert!(session.peer_pubkey.lock().await.is_none());
    }

    #[tokio::test]
    async fn no_current_session_clears_nothing() {
        let session = SessionState::new();
        *session.peer_pubkey.lock().await = Some([0x42; 32]);
        let current = session.current_serial.lock().await;
        assert!(!clear_cached_peer_if_current(&current, &session.peer_pubkey, "peer-a").await);
        assert!(session.peer_pubkey.lock().await.is_some());
    }
}
