use clap::Parser;
use openmirror_core::transport::adb;
use serde::Serialize;

mod stream;

#[derive(Parser)]
#[command(name = "openmirror", version, about = "OpenMirror CLI")]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(clap::Subcommand)]
enum Command {
    /// List connected ADB devices
    Devices,
    /// Deploy the server APK to a connected device
    Deploy {
        apk: String,
        #[arg(short, long)]
        serial: Option<String>,
        #[arg(short, long, default_value = "7100")]
        port: u16,
    },
    /// Stream live H.264 to ffplay (install ffmpeg first)
    Stream {
        serial: Option<String>,
        #[arg(short, long, default_value = "7100")]
        port: u16,
    },
    /// Print system and device diagnostics as JSON
    Diagnostics,
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let cli = Cli::parse();
    match cli.command {
        Command::Devices => {
            let devices = adb::list_devices().await?;
            if devices.is_empty() {
                println!("no devices connected");
            } else {
                for d in &devices {
                    println!("{} ({})", d.serial, d.state);
                }
            }
        }
        Command::Deploy { apk, serial, port } => {
            let serial = resolve_serial(serial).await?;
            println!("deploying to {serial}...");
            let out = adb::deploy_and_launch(&serial, &apk, port).await?;
            println!("ok: {out}");
        }
        Command::Stream { serial, port } => {
            let serial = resolve_serial(serial).await?;
            println!("streaming from {serial} on port {port}...");
            stream::start(&serial, port)?;
        }
        Command::Diagnostics => {
            let diag = collect_diagnostics().await?;
            println!("{}", serde_json::to_string_pretty(&diag)?);
        }
    }
    Ok(())
}

async fn resolve_serial(serial: Option<String>) -> anyhow::Result<String> {
    match serial {
        Some(s) => Ok(s),
        None => {
            let devices = adb::list_devices().await?;
            devices.into_iter().next()
                .map(|d| d.serial)
                .ok_or_else(|| anyhow::anyhow!("no devices connected"))
        }
    }
}

#[derive(Serialize)]
struct Diagnostics {
    version: String,
    platform: String,
    devices: Vec<DeviceDiagnostics>,
}

#[derive(Serialize)]
struct DeviceDiagnostics {
    serial: String,
    state: String,
}

async fn collect_diagnostics() -> anyhow::Result<Diagnostics> {
    let devices = adb::list_devices().await
        .unwrap_or_default()
        .into_iter()
        .map(|d| DeviceDiagnostics {
            serial: d.serial,
            state: d.state,
        })
        .collect();

    Ok(Diagnostics {
        version: env!("CARGO_PKG_VERSION").to_string(),
        platform: std::env::consts::OS.to_string(),
        devices,
    })
}
