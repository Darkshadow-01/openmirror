mod commands;
mod controls;
mod recording;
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
        "https://examplePublicKey@o0.ingest.sentry.io/0", // placeholder DSN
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
        connect_wifi,
        start_recording,
        stop_recording,
    ]);

    #[cfg(debug_assertions)]
    if let Err(e) = builder.export(Typescript::default(), "../src/bindings.ts") {
        tracing::warn!("specta export failed: {e}");
    }

    tauri::Builder::default()
        .manage(SessionState::new())
        .manage(Arc::new(RecordingState::new()))
        .setup(|app| {
            // Setup system tray
            tray::setup_tray(app.handle())?;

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
            Ok(())
        })
        .invoke_handler(builder.invoke_handler())
        .run(tauri::generate_context!())
        .expect("error while running OpenMirror");
}
