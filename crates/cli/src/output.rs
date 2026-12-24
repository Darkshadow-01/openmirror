// Stable CLI output shapes. JSON success objects always carry `"ok": true`
// and a command-specific shape; errors are `{"ok":false,"error":{...}}`.

use std::path::Path;

use serde::Serialize;
use serde_json::{json, Value};

use crate::cli::InputCommand;
use crate::error::AppError;
use crate::ipc::SessionStatus;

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
}
