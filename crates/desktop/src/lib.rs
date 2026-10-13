mod commands;
mod controls;
mod render;
mod tray;

// U3 bench seam (benches/latency.rs): re-export the render-stage items that
// are already `pub` inside `mod render`, so the bench can measure the real
// functions without widening anything else.
pub use render::{gpu_convert, DecodedFrame, FrameQueue};

use std::sync::{Arc, Mutex};

use commands::*;
use render::{FrameSlot, Renderer};
#[cfg(debug_assertions)]
use specta_typescript::Typescript;
use tauri::Manager;
use tauri_specta::{collect_commands, Builder};

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    // Crash reporter — opt-in gate (scorecard + AGENTS.md: telemetry requires
    // explicit opt-in). The feature flag only *compiles* the reporter; it is
    // initialized only when the SQLite consent flag reads true (Privacy tab,
    // effective next launch). Any problem reading the flag fails safe to OFF.
    #[cfg(feature = "crash-report")]
    let _sentry_guard = commands::privacy::crash_reporting_enabled_from_disk().then(|| {
        sentry::init((
            option_env!("SENTRY_DSN").unwrap_or(""), // Set SENTRY_DSN env var to enable
            sentry::ClientOptions {
                release: sentry::release_name!(),
                ..Default::default()
            },
        ))
    });

    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "openmirror=debug".into()),
        )
        .init();

    let builder = Builder::<tauri::Wry>::new().commands(collect_commands![
        list_devices,
        list_ios_devices,
        forward_port,
        establish_forward,
        get_app_info,
        start_raw_session,
        stop_session,
        active_session_serial,
        verify_fingerprint,
        reject_fingerprint,
        list_trusted_peers,
        revoke_trusted_peer,
        get_retention_days,
        set_retention_days,
        clear_session_history,
        get_auto_pause_minutes,
        set_auto_pause_minutes,
        get_control_events_logging,
        set_control_events_logging,
        get_crash_reporting_enabled,
        set_crash_reporting_enabled,
        send_touch,
        send_key,
        send_keycode,
        send_scroll,
        send_rotate,
        send_clipboard,
        take_screenshot,
        start_wifi_discovery,
        stop_wifi_discovery,
        connect_wifi,
    ]);

    // H2/M1: `crates/desktop/src/bindings.ts` is the single tracked copy of
    // this artifact (inside the frontend tsconfig `include`, so `tsc`
    // typechecks it and the typed `invoke` wrapper derives from it).
    // `CARGO_MANIFEST_DIR` keeps the path CWD-independent when a debug build
    // regenerates it at startup; the `@ts-nocheck` header keeps
    // tauri-specta's unused boilerplate (`TAURI_CHANNEL`, `__makeEvents__`)
    // from failing the frontend's strict `noUnusedLocals`.
    #[cfg(debug_assertions)]
    {
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/src/bindings.ts");
        if let Err(e) = builder.export(Typescript::default().header("// @ts-nocheck"), path) {
            tracing::warn!("specta export failed for {path}: {e}");
        }
    }

    let db_state = Arc::new(DatabaseState::new());
    let db_state_clone = db_state.clone();

    // Track C (binary frame pipeline): newest-wins RGBA slot shared by the
    // render loop (writer) and the `frame:` protocol handler (reader). The
    // `render:frame` event is now only a {width,height} ping — bytes are PULLED
    // by the WebView, so stale frames die in this slot instead of queueing.
    let frame_slot: Arc<Mutex<Option<FrameSlot>>> = Arc::default();
    let frame_slot_protocol = frame_slot.clone();
    let frame_slot_setup = frame_slot.clone();

    tauri::Builder::default()
        .manage(SessionState::new())
        .manage(db_state)
        .manage(WifiDiscoveryState::new())
        // Scheme registration is Builder-level, NOT ACL'd — no capability entry
        // needed or wanted. The handler serves one in-memory slot only.
        .register_uri_scheme_protocol("frame", move |_ctx, req| {
            serve_frame(req.method(), &frame_slot_protocol)
        })
        .setup(move |app| {
            // Setup system tray
            tray::setup_tray(app.handle())?;

            // Initialize database before anything else
            let db_state = db_state_clone.clone();
            let handle = app.handle().clone();
            tauri::async_runtime::spawn(async move {
                // ponytail: DB init awaited before renderer starts — prevents
                // race where session commands fire before DB is ready
                match db_state.init().await {
                    Ok(()) => {
                        tracing::info!("[db] Database initialized");

                        // G3: one retention sweep at startup, then hourly —
                        // owned by this background task so a large pass never
                        // delays mirror startup (first interval tick is +1h).
                        run_retention_sweep(&db_state, &recordings_dir()).await;
                        let sweep_state = db_state.clone();
                        tauri::async_runtime::spawn(async move {
                            let mut tick = tokio::time::interval_at(
                                tokio::time::Instant::now()
                                    + std::time::Duration::from_secs(60 * 60),
                                std::time::Duration::from_secs(60 * 60),
                            );
                            tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
                            loop {
                                tick.tick().await;
                                run_retention_sweep(&sweep_state, &recordings_dir()).await;
                            }
                        });
                    }
                    Err(e) => {
                        tracing::error!("[db] Failed to initialize database: {e}");
                    }
                }

                // Start renderer loop after DB is ready
                match Renderer::new(handle.clone(), frame_slot_setup.clone()).await {
                    Ok(renderer) => {
                        handle.manage(renderer.clone());
                        loop {
                            renderer.wait_for_frame().await;
                            let _ = renderer.render_frame().await;
                        }
                    }
                    Err(e) => {
                        tracing::error!("Failed to initialize renderer: {e}");
                    }
                }
            });

            Ok(())
        })
        .invoke_handler(builder.invoke_handler())
        .run(tauri::generate_context!())
        .expect("error while running OpenMirror");
}

/// Pure body of the `frame:` URI-scheme handler (Track C — binary frame
/// pipeline): serve the newest converted frame from the in-memory slot.
///
/// GET takes the slot (newest-wins, zero-copy move of the RGBA buffer);
/// an empty slot answers 204 (the WebView keeps its last bitmap); anything
/// else is 405. The request path is deliberately IGNORED — this serves one
/// in-memory post-decrypt RGBA slot and nothing else, ever. The CORS header
/// lets the WebView READ the body cross-origin (app origin ≠ `frame://`).
fn serve_frame(
    method: &tauri::http::Method,
    slot: &Mutex<Option<FrameSlot>>,
) -> tauri::http::Response<Vec<u8>> {
    let response = tauri::http::Response::builder()
        .header(
            tauri::http::header::ACCESS_CONTROL_ALLOW_ORIGIN,
            tauri::http::HeaderValue::from_static("*"),
        )
        // Cross-origin fetches can't read x-frame-w/h without this — the
        // browser hides them, Number(null) = 0, and ImageData(w=0) throws,
        // silently dropping every frame (live-device bug 2026-10-11: the
        // 200s flowed but the canvas never painted).
        .header(
            "access-control-expose-headers",
            tauri::http::HeaderValue::from_static("x-frame-w, x-frame-h"),
        )
        .header(
            tauri::http::header::CONTENT_TYPE,
            tauri::http::HeaderValue::from_static("application/octet-stream"),
        );
    if method != tauri::http::Method::GET {
        return response
            .status(405)
            .body(Vec::new())
            .expect("static 405 response");
    }
    match slot.lock().unwrap_or_else(|e| e.into_inner()).take() {
        Some(frame) => response
            .header("x-frame-w", frame.width.to_string())
            .header("x-frame-h", frame.height.to_string())
            .body(frame.rgba)
            .expect("static frame response"),
        None => response
            .status(204)
            .body(Vec::new())
            .expect("static 204 response"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use specta_typescript::Typescript;
    use tauri_specta::{collect_commands, Builder};

    #[test]
    fn export_bindings() {
        let builder = Builder::<tauri::Wry>::new().commands(collect_commands![
            list_devices,
            list_ios_devices,
            forward_port,
            establish_forward,
            get_app_info,
            start_raw_session,
            stop_session,
            active_session_serial,
            verify_fingerprint,
            reject_fingerprint,
            list_trusted_peers,
            revoke_trusted_peer,
            get_retention_days,
            set_retention_days,
            clear_session_history,
            get_auto_pause_minutes,
            set_auto_pause_minutes,
            get_control_events_logging,
            set_control_events_logging,
            get_crash_reporting_enabled,
            set_crash_reporting_enabled,
            send_touch,
            send_key,
            send_keycode,
            send_scroll,
            send_rotate,
            send_clipboard,
            take_screenshot,
            start_wifi_discovery,
            stop_wifi_discovery,
            connect_wifi,
        ]);

        // H2/M1: `crates/desktop/src/bindings.ts` is the single tracked copy
        // (inside the frontend tsconfig `include`, so `tsc` typechecks it and
        // the typed `invoke` wrapper derives from it). `CARGO_MANIFEST_DIR`
        // keeps the write CWD-independent; the `@ts-nocheck` header keeps
        // tauri-specta's unused boilerplate from failing strict
        // `noUnusedLocals`.
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/src/bindings.ts");
        builder
            .export(Typescript::default().header("// @ts-nocheck"), path)
            .unwrap();
    }
}

/// Track C: `frame:` protocol handler contract (AGENTS — every new protocol
/// behavior gets a test).
#[cfg(test)]
mod frame_protocol_tests {
    use super::*;
    use tauri::http;

    fn stored(width: u32, height: u32, rgba: Vec<u8>) -> Mutex<Option<FrameSlot>> {
        Mutex::new(Some(FrameSlot {
            width,
            height,
            rgba,
        }))
    }

    /// take() hands the frame to the caller AND clears the slot — a second
    /// GET must not see it again (newest-wins, single consumer).
    #[test]
    fn frame_protocol_get_returns_frame_and_clears_slot() {
        let slot = stored(2, 1, vec![1, 2, 3, 4, 5, 6, 7, 8]);
        let response = serve_frame(&http::Method::GET, &slot);
        assert_eq!(response.status(), 200);
        assert_eq!(response.body().as_slice(), &[1, 2, 3, 4, 5, 6, 7, 8]);
        assert!(
            slot.lock().unwrap().is_none(),
            "slot must be cleared after take()"
        );
    }

    /// Nothing new since the last pull → 204 (WebView keeps its bitmap).
    #[test]
    fn frame_protocol_second_get_is_204() {
        let slot = stored(2, 1, vec![1, 2, 3, 4]);
        assert_eq!(serve_frame(&http::Method::GET, &slot).status(), 200);
        let second = serve_frame(&http::Method::GET, &slot);
        assert_eq!(second.status(), 204);
        assert!(second.body().is_empty());
    }

    /// Only GET is served; a bad method must not consume the frame.
    #[test]
    fn frame_protocol_non_get_is_405() {
        let slot = stored(2, 1, vec![1, 2, 3, 4]);
        let response = serve_frame(&http::Method::POST, &slot);
        assert_eq!(response.status(), 405);
        assert!(response.body().is_empty());
        assert_eq!(serve_frame(&http::Method::GET, &slot).status(), 200);
    }

    /// CORS + content type + dims headers, on both the 200 and the 204 path
    /// (the WebView must be able to READ a 204 too).
    #[test]
    fn frame_protocol_headers_are_correct() {
        let slot = stored(64, 128, vec![0u8; 64 * 128 * 4]);
        let response = serve_frame(&http::Method::GET, &slot);
        let h = response.headers();
        assert_eq!(
            h.get("access-control-allow-origin")
                .unwrap()
                .to_str()
                .unwrap(),
            "*"
        );
        // Without expose-headers the WebView cannot read x-frame-w/h from the
        // cross-origin response → first frame silently dropped (live bug).
        assert_eq!(
            h.get("access-control-expose-headers")
                .unwrap()
                .to_str()
                .unwrap(),
            "x-frame-w, x-frame-h"
        );
        assert_eq!(
            h.get("content-type").unwrap().to_str().unwrap(),
            "application/octet-stream"
        );
        assert_eq!(h.get("x-frame-w").unwrap().to_str().unwrap(), "64");
        assert_eq!(h.get("x-frame-h").unwrap().to_str().unwrap(), "128");

        let empty = serve_frame(&http::Method::GET, &slot);
        assert_eq!(empty.status(), 204);
        assert_eq!(
            empty
                .headers()
                .get("access-control-allow-origin")
                .unwrap()
                .to_str()
                .unwrap(),
            "*"
        );
    }
}
