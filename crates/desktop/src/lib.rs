mod audio;
mod commands;
mod controls;
mod db;
mod recording;
mod render;
mod tray;
#[cfg(feature = "grpc")]
mod grpc;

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
        deploy_and_launch,
        forward_port,
        get_app_info,
        start_raw_session,
        stop_session,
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
        get_recent_sessions,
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

            // Initialize database
            let db_state = db_state_clone.clone();
            tauri::async_runtime::spawn(async move {
                match db_state.init().await {
                    Ok(()) => tracing::info!("[db] Database initialized"),
                    Err(e) => tracing::error!("[db] Failed to initialize database: {e}"),
                }
            });

            let handle = app.handle().clone();
            tauri::async_runtime::spawn(async move {
                match Renderer::new(handle.clone()).await {
                    Ok(renderer) => {
                        handle.manage(renderer.clone());
                        loop {
                            let _ = renderer.render_frame().await;
                            tokio::time::sleep(tokio::time::Duration::from_millis(1)).await;
                        }
                    }
                    Err(e) => {
                        tracing::error!("Failed to initialize renderer: {e}");
                    }
                }
            });

            // Start gRPC server if feature is enabled
            #[cfg(feature = "grpc")]
            {
                let grpc_port = 50051;
                tauri::async_runtime::spawn(async move {
                    tracing::info!("[grpc] starting gRPC server on port {grpc_port}");
                    if let Err(e) = crate::grpc::run_server(grpc_port).await {
                        tracing::error!("[grpc] gRPC server error: {e}");
                    }
                });
            }

            Ok(())
        })
        .invoke_handler(builder.invoke_handler())
        .run(tauri::generate_context!())
        .expect("error while running OpenMirror");
}
