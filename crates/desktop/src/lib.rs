mod commands;
mod controls;
mod render;
mod tray;

use std::sync::Arc;

use commands::*;
use render::Renderer;
#[cfg(debug_assertions)]
use specta_typescript::Typescript;
use tauri::Manager;
use tauri_specta::{collect_commands, Builder};

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    // Initialize crash reporter if feature is enabled
    #[cfg(feature = "crash-report")]
    let _sentry_guard = sentry::init((
        option_env!("SENTRY_DSN").unwrap_or(""), // Set SENTRY_DSN env var to enable
        sentry::ClientOptions {
            release: sentry::release_name!(),
            ..Default::default()
        },
    ));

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
        get_app_info,
        start_raw_session,
        stop_session,
        verify_fingerprint,
        reject_fingerprint,
        send_touch,
        send_key,
        send_scroll,
        send_rotate,
        take_screenshot,
        start_wifi_discovery,
        stop_wifi_discovery,
        connect_wifi,
        start_recording,
        stop_recording,
    ]);

    #[cfg(debug_assertions)]
    if let Err(e) = builder.export(Typescript::default(), "../src/bindings.ts") {
        tracing::warn!("specta export failed: {e}");
    }

    let db_state = Arc::new(DatabaseState::new());
    let db_state_clone = db_state.clone();

    tauri::Builder::default()
        .manage(SessionState::new())
        .manage(Arc::new(RecordingState::new()))
        .manage(db_state)
        .manage(WifiDiscoveryState::new())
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
                    }
                    Err(e) => {
                        tracing::error!("[db] Failed to initialize database: {e}");
                    }
                }

                // Start renderer loop after DB is ready
                match Renderer::new(handle.clone()).await {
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

#[cfg(test)]
mod tests {
    use super::*;
    use tauri_specta::{collect_commands, Builder};
    use specta_typescript::Typescript;

    #[test]
    fn export_bindings() {
        let builder = Builder::<tauri::Wry>::new().commands(collect_commands![
            list_devices,
            list_ios_devices,
            forward_port,
            get_app_info,
            start_raw_session,
            stop_session,
            verify_fingerprint,
            reject_fingerprint,
            send_touch,
            send_key,
            send_scroll,
            send_rotate,
            take_screenshot,
            start_wifi_discovery,
            stop_wifi_discovery,
            connect_wifi,
            start_recording,
            stop_recording,
        ]);
        
        let out_dir = std::path::PathBuf::from("../../src");
        if out_dir.exists() {
            builder.export(Typescript::default(), "../../src/bindings.ts").unwrap();
        } else {
            // Use local if we're not running from workspace root
            let _ = builder.export(Typescript::default(), "../src/bindings.ts");
        }
    }
}
