// Stable CLI output shapes. JSON success objects always carry `"ok": true`
// and a command-specific shape; errors are `{"ok":false,"error":{...}}`.

use std::path::Path;

use serde::Serialize;
use serde_json::{json, Value};

use crate::cli::InputCommand;
use crate::error::AppError;
use crate::ipc::SessionStatus;
use openmirror_core::diagnostics::{CheckStatus, DiagnosticsReport};

pub fn error_json(error: &AppError) -> Value {
    json!({
        "ok": false,
        "error": {
            "code": error.code,
            "message": error.message,
        }
    })
}

pub fn error_line(error: &AppError) -> String {
    format!("error [{}]: {}", error.code, error.message)
}

#[derive(Debug, Serialize)]
pub struct SessionOutput {
    pub ok: bool,
    #[serde(flatten)]
    pub status: SessionStatus,
}

impl SessionOutput {
    pub fn new(status: SessionStatus) -> Self {
        Self { ok: true, status }
    }
}

pub fn input_json(command: &InputCommand) -> Value {
    match command {
        InputCommand::Tap { x, y } => {
            json!({ "ok": true, "action": "tap", "x": x, "y": y })
        }
        InputCommand::Key { keycode } => {
            json!({ "ok": true, "action": "key", "keycode": keycode })
        }
        InputCommand::Scroll { hscroll, vscroll } => {
            json!({ "ok": true, "action": "scroll", "hscroll": hscroll, "vscroll": vscroll })
        }
        InputCommand::DeviceControl { control } => {
            json!({ "ok": true, "action": "device_control", "control": control.as_str() })
        }
    }
}

#[derive(Debug, Serialize)]
pub struct ScreenshotOutput {
    pub ok: bool,
    pub output: String,
    pub bytes: usize,
}

impl ScreenshotOutput {
    pub fn new(path: &Path, bytes: usize) -> Self {
        Self {
            ok: true,
            output: path.display().to_string(),
            bytes,
        }
    }
}

#[derive(Debug, Serialize)]
pub struct DiagnosticsOutput {
    pub ok: bool,
    #[serde(flatten)]
    pub report: DiagnosticsReport,
}

pub fn print_diagnostics(json_mode: bool, report: &DiagnosticsReport) -> Result<(), AppError> {
    if json_mode {
        println!(
            "{}",
            serde_json::to_string(&DiagnosticsOutput {
                ok: true,
                report: report.clone(),
            })
            .map_err(|e| AppError::runtime("internal", e.to_string()))?
        );
    } else {
        if report.session.connected {
            let mut details = Vec::new();
            if let Some(transport) = &report.session.transport {
                details.push(format!("transport {transport}"));
            }
            if let Some(port) = report.session.port {
                details.push(format!("port {port}"));
            }
            if let Some(route) = &report.session.route {
                details.push(format!("route {route}"));
            }
            if let Some(epoch) = report.session.key_epoch {
                details.push(format!("key epoch {epoch}"));
            }
            if let Some(verified) = report.session.sas_verified {
                details.push(format!(
                    "sas verified: {}",
                    if verified { "yes" } else { "no" }
                ));
            }
            if let Some(rtt) = report.session.rtt_ms {
                details.push(format!("rtt {rtt}ms"));
            }
            if let Some(bitrate) = report.session.abr_bitrate_kbps {
                details.push(format!("abr {bitrate} kbps"));
            }
            if let Some(error) = &report.session.last_error {
                details.push(format!("last error {error}"));
            }
            println!("session: connected ({})", details.join(", "));
        } else {
            println!("session: not connected");
        }
        for item in &report.checks {
            let status = match item.status {
                CheckStatus::Ok => "ok",
                CheckStatus::Warn => "warn",
                CheckStatus::Error => "error",
                CheckStatus::Unavailable => "unavailable",
            };
            println!("[{status}] {}: {}", item.id, item.summary);
            if let Some(hint) = &item.hint {
                println!("  hint: {hint}");
            }
        }
    }
    Ok(())
}

pub fn print_status(json_mode: bool, status: &SessionStatus) -> Result<(), AppError> {
    if json_mode {
        println!(
            "{}",
            serde_json::to_string(&SessionOutput::new(status.clone()))
                .map_err(|e| AppError::runtime("internal", e.to_string()))?
        );
    } else if status.connected {
        println!(
            "connected: {} ({}, port {})",
            status.serial.as_deref().unwrap_or("?"),
            status.transport.as_deref().unwrap_or("?"),
            status.port.unwrap_or(0)
        );
        if let Some(sas) = &status.sas {
            println!("sas: {sas}");
        }
        if status.sas_verified {
            println!("sas verified: yes");
        } else {
            println!("sas verified: no");
            println!(
                "compare the SAS with the device, then run: openmirror trust --sas \"<six words>\""
            );
        }
    } else {
        println!("not connected");
    }
    Ok(())
}

pub fn print_input(json_mode: bool, command: &InputCommand) -> Result<(), AppError> {
    if json_mode {
        println!(
            "{}",
            serde_json::to_string(&input_json(command))
                .map_err(|e| AppError::runtime("internal", e.to_string()))?
        );
    } else {
        match command {
            InputCommand::Tap { x, y } => println!("sent tap ({x}, {y})"),
            InputCommand::Key { keycode } => println!("sent key {keycode}"),
            InputCommand::Scroll { hscroll, vscroll } => {
                println!("sent scroll ({hscroll}, {vscroll})")
            }
            InputCommand::DeviceControl { control } => {
                println!("sent device control {}", control.as_str())
            }
        }
    }
    Ok(())
}

pub fn print_screenshot(json_mode: bool, path: &Path, bytes: usize) -> Result<(), AppError> {
    if json_mode {
        println!(
            "{}",
            serde_json::to_string(&ScreenshotOutput::new(path, bytes))
                .map_err(|e| AppError::runtime("internal", e.to_string()))?
        );
    } else {
        println!("saved screenshot to {} ({bytes} bytes)", path.display());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cli::DeviceControlAction;

    #[test]
    fn session_json_shape_connected_and_disconnected() {
        let connected = SessionStatus {
            connected: true,
            serial: Some("SER123".into()),
            transport: Some("usb".into()),
            port: Some(7100),
            sas: Some("one two three four five six".into()),
            sas_verified: false,
            route: Some("usb_active".into()),
            key_epoch: Some(1),
            rtt_ms: None,
            abr_bitrate_kbps: None,
            last_error: None,
        };
        let value = serde_json::to_value(SessionOutput::new(connected)).unwrap();
        assert_eq!(
            value,
            json!({
                "ok": true,
                "connected": true,
                "serial": "SER123",
                "transport": "usb",
                "port": 7100,
                "sas": "one two three four five six",
                "sas_verified": false,
                "route": "usb_active",
                "key_epoch": 1,
            })
        );

        let disconnected =
            serde_json::to_value(SessionOutput::new(SessionStatus::not_connected())).unwrap();
        assert_eq!(
            disconnected,
            json!({
                "ok": true,
                "connected": false,
                "serial": null,
                "transport": null,
                "port": null,
                "sas": null,
                "sas_verified": false,
            })
        );
    }

    #[test]
    fn input_json_shapes_are_stable() {
        assert_eq!(
            input_json(&InputCommand::Tap { x: 1.5, y: 2.0 }),
            json!({"ok": true, "action": "tap", "x": 1.5, "y": 2.0})
        );
        assert_eq!(
            input_json(&InputCommand::Key { keycode: 66 }),
            json!({"ok": true, "action": "key", "keycode": 66})
        );
        assert_eq!(
            input_json(&InputCommand::Scroll {
                hscroll: -1.0,
                vscroll: 2.0
            }),
            json!({"ok": true, "action": "scroll", "hscroll": -1.0, "vscroll": 2.0})
        );
        assert_eq!(
            input_json(&InputCommand::DeviceControl {
                control: DeviceControlAction::StayAwakeOn
            }),
            json!({"ok": true, "action": "device_control", "control": "stay_awake_on"})
        );
    }

    #[test]
    fn error_json_shape_is_stable() {
        let error = AppError::runtime("not_connected", "no active session");
        assert_eq!(
            error_json(&error),
            json!({
                "ok": false,
                "error": {"code": "not_connected", "message": "no active session"}
            })
        );
        assert_eq!(error.exit_code(), 1);
        assert_eq!(AppError::usage("bad args").exit_code(), 2);
    }

    #[test]
    fn screenshot_json_shape_is_stable() {
        let value = serde_json::to_value(ScreenshotOutput::new(Path::new("shot.png"), 42)).unwrap();
        assert_eq!(
            value,
            json!({"ok": true, "output": "shot.png", "bytes": 42})
        );
    }

    #[test]
    fn diagnostics_json_shape_is_stable() {
        let report = DiagnosticsReport {
            version: openmirror_core::diagnostics::DIAGNOSTICS_VERSION,
            session: openmirror_core::diagnostics::SessionDiagnostics::default(),
            checks: vec![openmirror_core::diagnostics::DiagnosticCheck {
                id: "adb".into(),
                status: CheckStatus::Ok,
                summary: "ADB is ready".into(),
                hint: None,
            }],
        };
        let value = serde_json::to_value(DiagnosticsOutput { ok: true, report }).unwrap();
        assert_eq!(
            value,
            json!({
                "ok": true,
                "version": 1,
                "session": {
                    "connected": false,
                    "transport": null,
                    "port": null,
                    "route": null,
                    "key_epoch": null,
                    "sas_verified": null,
                    "rtt_ms": null,
                    "abr_bitrate_kbps": null,
                    "last_error": null,
                },
                "checks": [{
                    "id": "adb",
                    "status": "ok",
                    "summary": "ADB is ready",
                    "hint": null,
                }],
            })
        );
    }
}
