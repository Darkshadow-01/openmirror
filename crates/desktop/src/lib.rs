mod audio;
mod commands;
mod controls;
mod render;

#[cfg(feature = "test-bridge")]
pub mod bridge;

// U3 bench seam (benches/latency.rs): re-export the render-stage items that
// are already `pub` inside `mod render`, so the bench can measure the real
// functions without widening anything else.
pub use render::{gpu_convert, surface, DecodedFrame, FrameQueue};

use std::sync::{Arc, Mutex};

use audio::AudioOutputDevice;
use commands::*;
use openmirror_core::diagnostics::DiagnosticsReport;
use render::{FrameSlot, NativeSurfaceInit, Renderer};
#[cfg(debug_assertions)]
use specta_typescript::{BigIntExportBehavior, Typescript};
use tauri::{Listener, Manager};
use tauri_specta::{collect_commands, Builder};

/// Headless release smoke check (`openmirror-desktop --release-smoke <resource-dir>`):
/// verifies the FFmpeg capability, bundled signed APK in the packaged resource
/// directory and a real H.264 software decode without opening a WebView. Used
/// on release artifacts; never falls back to dev build outputs.
pub fn run_release_smoke(resource_dir: std::path::PathBuf) -> Result<String, String> {
    if !CapabilitiesPayload::current().video {
        return Err("video capability is false (built without the ffmpeg feature)".into());
    }
    #[cfg(feature = "ffmpeg")]
    {
        let apk = resource_dir.join(commands::BUNDLED_APK_REL);
        let meta = std::fs::metadata(&apk)
            .map_err(|e| format!("bundled APK {} unreadable: {e}", apk.display()))?;
        if !meta.is_file() {
            return Err(format!("bundled APK {} is not a file", apk.display()));
        }
        let mut magic = [0u8; 4];
        use std::io::Read;
        std::fs::File::open(&apk)
            .and_then(|mut f| f.read_exact(&mut magic))
            .map_err(|e| format!("bundled APK {} unreadable: {e}", apk.display()))?;
        if &magic != b"PK\x03\x04" {
            return Err(format!(
                "bundled APK {} is not a ZIP/APK archive",
                apk.display()
            ));
        }
        let (width, height) = render::release_smoke_decode()?;
        Ok(serde_json::json!({
            "video": true,
            "decoded": { "width": width, "height": height },
            "apk": apk.to_string_lossy(),
        })
        .to_string())
    }
    #[cfg(not(feature = "ffmpeg"))]
    {
        let _ = resource_dir;
        Err("built without the ffmpeg feature".into())
    }
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "openmirror=debug".into()),
        )
        .init();

    let builder = Builder::<tauri::Wry>::new()
        .commands(collect_commands![
            list_devices,
            pair_wireless_device,
            forward_port,
            establish_forward,
            get_app_info,
            get_capabilities,
            diagnose_connection,
            get_app_settings,
            set_app_setting,
            list_audio_output_devices,
            discover_lan_devices,
            list_saved_lan_endpoints,
            save_lan_endpoint,
            delete_saved_lan_endpoint,
            create_lan_pairing_qr,
            list_paired_devices,
            rename_paired_device,
            set_paired_device_prefs,
            set_paired_device_permissions,
            get_device_video_capabilities,
            forget_paired_device,
            list_session_history,
            pair_lan_device,
            pair_lan_device_qr,
            cancel_lan_pairing,
            sync_clipboard,
            send_notification_reply,
            send_file,
            cancel_file_transfer,
            pause_file_transfer,
            resume_file_transfer,
            start_raw_session,
            stop_session,
            verify_fingerprint,
            reject_fingerprint,
            send_touch,
            send_multi_touch,
            send_key,
            send_text,
            send_keycode,
            send_scroll,
            send_device_control,
            send_input_mode,
            send_relative_mouse,
            send_rotate,
            take_screenshot,
        ])
        .typ::<TransportHandoffPayload>()
        .typ::<ClipboardRemotePayload>()
        .typ::<NotificationReceivedPayload>()
        .typ::<TransferUpdatePayload>()
        .typ::<LanPairingPayload>()
        .typ::<LanPairingQrPayload>()
        .typ::<AudioOutputDevice>()
        .typ::<PairedDevicePermissionsPayload>()
        .typ::<PairedDevicePayload>()
        .typ::<VideoCapabilitiesPayload>()
        .typ::<SessionHistoryPayload>()
        .typ::<DiagnosticsReport>();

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
        if let Err(e) = builder.export(
            Typescript::default()
                .bigint(BigIntExportBehavior::Number)
                .header("// @ts-nocheck"),
            path,
        ) {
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

    let continuity = Arc::new(ContinuityState::new());
    #[cfg(feature = "ffmpeg")]
    let renderer_continuity = continuity.clone();

    tauri::Builder::default()
        .manage(SessionState::new())
        .manage(continuity)
        .manage(db_state)
        // Scheme registration is Builder-level, NOT ACL'd — no capability entry
        // needed or wanted. The handler serves one in-memory slot only.
        .register_uri_scheme_protocol("frame", move |_ctx, req| {
            serve_frame(req.method(), &frame_slot_protocol)
        })
        .setup(move |app| {
            // Native surface is opt-in until its presentation has been verified
            // on a display: the shared Tauri toplevel also hosts the WebView,
            // and a dedicated child subsurface is still pending. Default stays
            // on the proven `frame://` Canvas2D path.
            let surface_rect: Arc<Mutex<Option<render::surface::SurfaceRect>>> = Arc::default();
            let rect_sink = surface_rect.clone();
            app.listen("surface:rect", move |event| {
                if let Ok(rect) =
                    serde_json::from_str::<render::surface::SurfaceRect>(event.payload())
                {
                    if let Some(rect) = rect.sanitized() {
                        *rect_sink.lock().unwrap_or_else(|e| e.into_inner()) = Some(rect);
                    }
                }
            });
            let (native_target, native_window) = if native_surface_requested() {
                match app.get_webview_window("main") {
                    Some(window) => match window.inner_size() {
                        Ok(size) => match render::surface::SurfaceTargetHandle::from_window(
                            window.clone(),
                            size.width,
                            size.height,
                        ) {
                            Ok(target) => (Some(target), Some(window)),
                            Err(e) => {
                                tracing::warn!("[diag] native surface init failed: {e}");
                                (None, None)
                            }
                        },
                        Err(e) => {
                            tracing::warn!("[diag] native surface inner_size failed: {e}");
                            (None, None)
                        }
                    },
                    None => (None, None),
                }
            } else {
                (None, None)
            };
            let native_init = NativeSurfaceInit {
                target: native_target,
                window: native_window,
                rect: surface_rect,
            };

            // Initialize database before anything else
            let db_state = db_state_clone.clone();
            let handle = app.handle().clone();
            tauri::async_runtime::spawn(async move {
                // ponytail: DB init awaited before renderer starts — prevents
                // race where session commands fire before DB is ready
                match db_state.init().await {
                    Ok(()) => {
                        tracing::info!("[db] Database initialized");
                    }
                    Err(e) => {
                        tracing::error!("[db] Failed to initialize database: {e}");
                    }
                }

                // Start renderer loop after DB is ready
                match Renderer::new(handle.clone(), frame_slot_setup.clone(), native_init).await {
                    Ok(renderer) => {
                        #[cfg(feature = "ffmpeg")]
                        renderer_continuity.set_video_sink(renderer.clone());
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

/// Native surface is opt-in for now (`OPENMIRROR_NATIVE_SURFACE=1`):
/// `SurfaceTargetHandle` currently targets the shared Tauri toplevel, which
/// would paint over the WebView until the dedicated child surface lands.
fn native_surface_requested() -> bool {
    env_flag(std::env::var("OPENMIRROR_NATIVE_SURFACE").ok().as_deref())
}

/// Opt-in env flag: `1` / `true` / `yes` (case-insensitive) enables; anything
/// else, including unset, leaves the safe default path active.
fn env_flag(raw: Option<&str>) -> bool {
    matches!(
        raw.map(|v| v.trim().to_ascii_lowercase()).as_deref(),
        Some("1" | "true" | "yes")
    )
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
    use specta_typescript::{BigIntExportBehavior, Typescript};
    use tauri_specta::{collect_commands, Builder};

    #[test]
    fn export_bindings() {
        let builder = Builder::<tauri::Wry>::new()
            .commands(collect_commands![
                list_devices,
                pair_wireless_device,
                forward_port,
                establish_forward,
                get_app_info,
                get_capabilities,
                diagnose_connection,
                get_app_settings,
                set_app_setting,
                list_audio_output_devices,
                discover_lan_devices,
                list_saved_lan_endpoints,
                save_lan_endpoint,
                delete_saved_lan_endpoint,
                create_lan_pairing_qr,
                list_paired_devices,
                rename_paired_device,
                set_paired_device_prefs,
                set_paired_device_permissions,
                get_device_video_capabilities,
                forget_paired_device,
                list_session_history,
                pair_lan_device,
                pair_lan_device_qr,
                cancel_lan_pairing,
                sync_clipboard,
                send_notification_reply,
                send_file,
                cancel_file_transfer,
                pause_file_transfer,
                resume_file_transfer,
                start_raw_session,
                stop_session,
                verify_fingerprint,
                reject_fingerprint,
                send_touch,
                send_multi_touch,
                send_key,
                send_text,
                send_keycode,
                send_scroll,
                send_device_control,
                send_input_mode,
                send_relative_mouse,
                send_rotate,
                take_screenshot,
            ])
            .typ::<TransportHandoffPayload>()
            .typ::<ClipboardRemotePayload>()
            .typ::<NotificationReceivedPayload>()
            .typ::<TransferUpdatePayload>()
            .typ::<LanPairingPayload>()
            .typ::<LanPairingQrPayload>()
            .typ::<AudioOutputDevice>()
            .typ::<PairedDevicePermissionsPayload>()
            .typ::<PairedDevicePayload>()
            .typ::<VideoCapabilitiesPayload>()
            .typ::<SessionHistoryPayload>()
            .typ::<DiagnosticsReport>();

        // H2/M1: `crates/desktop/src/bindings.ts` is the single tracked copy
        // (inside the frontend tsconfig `include`, so `tsc` typechecks it and
        // the typed `invoke` wrapper derives from it). `CARGO_MANIFEST_DIR`
        // keeps the write CWD-independent; the `@ts-nocheck` header keeps
        // tauri-specta's unused boilerplate from failing strict
        // `noUnusedLocals`.
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/src/bindings.ts");
        builder
            .export(
                Typescript::default()
                    .bigint(BigIntExportBehavior::Number)
                    .header("// @ts-nocheck"),
                path,
            )
            .unwrap();
        // specta leaves trailing spaces on wrapped type lines; trim them so a
        // test run does not dirty the tracked file (`git diff --check`).
        let generated = std::fs::read_to_string(path).unwrap();
        let trimmed: String = generated
            .lines()
            .map(str::trim_end)
            .collect::<Vec<_>>()
            .join("\n");
        std::fs::write(path, format!("{trimmed}\n")).unwrap();
    }
}

/// Native-surface gate: only explicit opt-in values enable it; unset or
/// anything else keeps the proven `frame://` fallback active.
#[test]
fn env_flag_only_explicit_opt_in_enables() {
    for on in ["1", "true", "TRUE", "Yes", " yes "] {
        assert!(env_flag(Some(on)), "{on:?} must enable");
    }
    for off in ["", "0", "false", "no", "off", "2", "enabled"] {
        assert!(!env_flag(Some(off)), "{off:?} must not enable");
    }
    assert!(!env_flag(None));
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
