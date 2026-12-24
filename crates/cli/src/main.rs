// openmirror — headless CLI. Device traffic stays on the core encrypted
// transports; this binary only adds parsing, a detached session process, and
// stable output shapes.

mod cli;
mod completions;
mod error;
mod ipc;
mod output;
mod session;

use std::path::PathBuf;
use std::process::ExitCode;

use base64::Engine;
use serde_json::json;

use crate::cli::{Cli, Command};
use crate::error::AppError;
use crate::ipc::{RpcCommand, SessionStatus};

#[tokio::main]
async fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let json_requested = args.iter().any(|arg| arg == "--json");
    let cli = match cli::parse(args) {
        Ok(cli) => cli,
        Err(error) => {
            report(&error, json_requested);
            return ExitCode::from(error.exit_code() as u8);
        }
    };
    let json = cli.json;
    match run(cli).await {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            report(&error, json);
            ExitCode::from(error.exit_code() as u8)
        }
    }
}

fn report(error: &AppError, json: bool) {
    if json {
        println!("{}", output::error_json(error));
    } else {
        eprintln!("{}", output::error_line(error));
    }
}

async fn run(cli: Cli) -> Result<(), AppError> {
    match cli.command {
        Command::Help => {
            print!("{}", cli::HELP);
            Ok(())
        }
        Command::Version => {
            if cli.json {
                println!(
                    "{}",
                    json!({ "ok": true, "version": env!("CARGO_PKG_VERSION") })
                );
            } else {
                println!("openmirror {}", env!("CARGO_PKG_VERSION"));
            }
            Ok(())
        }
        Command::Completions { shell } => {
            print!("{}", completions::script(shell));
            Ok(())
        }
        Command::Connect {
            target,
            transport,
            port,
        } => {
            let status = session::connect(target, transport, port).await?;
            output::print_status(cli.json, &status)
        }
        Command::Disconnect => {
            let state_dir = ipc::state_dir();
            match ipc::request(&state_dir, RpcCommand::Disconnect).await {
                Ok(response) => {
                    let status = response.status.unwrap_or_else(SessionStatus::not_connected);
                    output::print_status(cli.json, &status)
                }
                Err(error) if error.code == "not_connected" => {
                    ipc::remove_state_file(&ipc::state_file_path(&state_dir));
                    output::print_status(cli.json, &SessionStatus::not_connected())
                }
                Err(error) => Err(error),
            }
        }
        Command::Status => {
            let state_dir = ipc::state_dir();
            match ipc::request(&state_dir, RpcCommand::Status).await {
                Ok(response) => {
                    let status = response.status.unwrap_or_else(SessionStatus::not_connected);
                    output::print_status(cli.json, &status)
                }
                Err(error) if error.code == "not_connected" => {
                    ipc::remove_state_file(&ipc::state_file_path(&state_dir));
                    output::print_status(cli.json, &SessionStatus::not_connected())
                }
                Err(error) => Err(error),
            }
        }
        Command::Diagnose => {
            let state_dir = ipc::state_dir();
            let status = match ipc::request(&state_dir, RpcCommand::Status).await {
                Ok(response) => response.status.filter(|status| status.connected),
                Err(error) if error.code == "not_connected" => {
                    ipc::remove_state_file(&ipc::state_file_path(&state_dir));
                    None
                }
                Err(error) => return Err(error),
            };
            let mut request = openmirror_core::diagnostics::DiagnosticsRequest::default();
            if let Some(status) = status {
                request.live = openmirror_core::diagnostics::SessionDiagnostics {
                    connected: true,
                    transport: status.transport.clone(),
                    port: status.port,
                    sas_verified: Some(status.sas_verified),
                    ..Default::default()
                };
                request.transport = status.transport.clone();
                if matches!(
                    status.transport.as_deref(),
                    Some("wifi" | "lan" | "wlan")
                ) {
                    request.lan_host = status.serial;
                    request.lan_port = status.port;
                } else {
                    request.local_port = status.port;
                }
            }
            let report = openmirror_core::diagnostics::diagnose(
                &openmirror_core::diagnostics::SystemProbe,
                &request,
            )
            .await;
            output::print_diagnostics(cli.json, &report)
        }
        Command::Trust { sas } => {
            let response = ipc::request(&ipc::state_dir(), RpcCommand::Trust { sas }).await?;
            let status = response.status.unwrap_or_else(SessionStatus::not_connected);
            output::print_status(cli.json, &status)
        }
        Command::Input(command) => {
            let response = ipc::request(
                &ipc::state_dir(),
                RpcCommand::Input {
                    event: command.clone(),
                },
            )
            .await?;
            let sent = response.input.unwrap_or(command);
            output::print_input(cli.json, &sent)
        }
        Command::Screenshot { output: path } => {
            let response = ipc::request(&ipc::state_dir(), RpcCommand::Screenshot).await?;
            let encoded = response.screenshot_b64.ok_or_else(|| {
                AppError::runtime("ipc", "screenshot response was missing image data")
            })?;
            let bytes = base64::engine::general_purpose::STANDARD
                .decode(encoded)
                .map_err(|e| AppError::runtime("ipc", format!("invalid screenshot data: {e}")))?;
            write_screenshot(&path, &bytes)?;
            output::print_screenshot(cli.json, &path, bytes.len())
        }
        Command::SessionDaemon {
            target,
            transport,
            port,
            result_file,
        } => session::run_daemon(target, transport, port, result_file).await,
    }
}

fn write_screenshot(path: &PathBuf, bytes: &[u8]) -> Result<(), AppError> {
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent).map_err(|e| {
                AppError::runtime(
                    "screenshot_write",
                    format!("failed to create {}: {e}", parent.display()),
                )
            })?;
        }
    }
    std::fs::write(path, bytes).map_err(|e| {
        AppError::runtime(
            "screenshot_write",
            format!("failed to write {}: {e}", path.display()),
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn screenshot_writes_bytes_and_creates_parent() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("nested").join("shot.png");
        write_screenshot(&path, b"png-bytes").unwrap();
        assert_eq!(std::fs::read(path).unwrap(), b"png-bytes");
    }
}
