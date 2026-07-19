use clap::Parser;
use openmirror_core::transport::adb;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

mod record;
mod stream;

#[derive(Parser)]
#[command(name = "openmirror", version, about = "OpenMirror CLI")]
struct Cli {
    #[command(subcommand)]
    command: Command,
    /// Output in JSON format
    #[arg(long, global = true)]
    json: bool,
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
    /// Connect to a device and start mirroring
    Connect {
        /// Device serial number
        serial: Option<String>,
        /// Transport type (usb or wifi)
        #[arg(short, long, default_value = "usb")]
        transport: String,
        /// Port for connection
        #[arg(short, long, default_value = "7100")]
        port: u16,
    },
    /// Send input events to the device
    Input {
        #[command(subcommand)]
        action: InputAction,
    },
    /// Capture a screenshot from the device
    Screenshot {
        /// Device serial number
        #[arg(short, long)]
        serial: Option<String>,
        /// Output file path
        #[arg(short, long, default_value = "screenshot.png")]
        output: String,
    },
    /// Record the mirrored session
    Record {
        /// Device serial number
        #[arg(short, long)]
        serial: Option<String>,
        /// Output file path (default: openmirror-<device>-<timestamp>.mp4)
        #[arg(short, long)]
        output: Option<String>,
        /// Output directory (default: ~/Videos/OpenMirror)
        #[arg(short, long)]
        dir: Option<String>,
        /// Duration in seconds
        #[arg(short, long, default_value = "30")]
        duration: u32,
    },
    /// Stream live H.264 to ffplay (install ffmpeg first)
    Stream {
        serial: Option<String>,
        #[arg(short, long, default_value = "7100")]
        port: u16,
    },
    /// List session history
    Sessions {
        /// Filter by date (YYYY-MM-DD)
        #[arg(short, long)]
        since: Option<String>,
        /// Output format (json or text)
        #[arg(short, long, default_value = "text")]
        format: String,
    },
    /// Print system and device diagnostics as JSON
    Diagnostics,
}

#[derive(clap::Subcommand)]
enum InputAction {
    /// Send a tap event
    Tap {
        /// X coordinate
        x: f32,
        /// Y coordinate
        y: f32,
        /// Device serial number
        #[arg(short, long)]
        serial: Option<String>,
    },
    /// Send a swipe event
    Swipe {
        /// Start X coordinate
        x1: f32,
        /// Start Y coordinate
        y1: f32,
        /// End X coordinate
        x2: f32,
        /// End Y coordinate
        y2: f32,
        /// Duration in milliseconds
        #[arg(short, long, default_value = "300")]
        duration_ms: u32,
        /// Device serial number
        #[arg(short, long)]
        serial: Option<String>,
    },
    /// Send a key event
    Key {
        /// Android keycode
        keycode: u32,
        /// Device serial number
        #[arg(short, long)]
        serial: Option<String>,
    },
    /// Send text input
    Text {
        /// Text to send
        text: String,
        /// Device serial number
        #[arg(short, long)]
        serial: Option<String>,
    },
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let cli = Cli::parse();
    match cli.command {
        Command::Devices => {
            let devices = adb::list_devices().await?;
            if cli.json {
                println!("{}", serde_json::to_string_pretty(&devices)?);
            } else {
                if devices.is_empty() {
                    println!("no devices connected");
                } else {
                    for d in &devices {
                        println!("{} ({})", d.serial, d.state);
                    }
                }
            }
        }
        Command::Deploy { apk, serial, port } => {
            let serial = resolve_serial(serial).await?;
            println!("deploying to {serial}...");
            let out = adb::deploy_and_launch(&serial, &apk, port).await?;
            println!("ok: {out}");
        }
        Command::Connect {
            serial,
            transport,
            port,
        } => {
            let serial = resolve_serial(serial).await?;
            println!("connecting to {serial} via {transport} on port {port}...");

            match transport.as_str() {
                "usb" => {
                    let apk = resolve_apk_path()?;
                    adb::deploy_and_launch(&serial, &apk.to_string_lossy(), port).await?;
                    println!("connected via USB on port {port}");
                }
                "wifi" => {
                    use openmirror_core::transport::Transport;
                    use std::time::Duration;
                    use tokio::time::timeout;

                    let addr = format!("{serial}:{port}");
                    let mut transport_conn =
                        openmirror_core::transport::quic::QuicTransport::connect(&addr)
                            .await
                            .map_err(|e| anyhow::anyhow!("{e}"))?;

                    println!("connected via WiFi, waiting for first frame...");
                    match timeout(Duration::from_secs(5), transport_conn.read_video_frame()).await {
                        Ok(Ok((seq, _ts, width, height, is_keyframe, data))) => {
                            println!("first frame: {width}x{height}, seq={seq}, keyframe={is_keyframe}, {} bytes", data.len());
                        }
                        Ok(Err(e)) => {
                            println!("error reading first frame: {e}");
                        }
                        Err(_) => {
                            println!("timeout waiting for first frame");
                        }
                    }
                }
                _ => {
                    println!("unknown transport: {transport} (use 'usb' or 'wifi')");
                }
            }
        }
        Command::Input { action } => {
            match action {
                InputAction::Tap { x, y, serial } => {
                    let serial = resolve_serial(serial).await?;
                    println!("sending tap ({x}, {y}) to {serial}...");
                    adb::shell(&serial, &format!("input tap {x} {y}")).await?;
                    println!("ok");
                }
                InputAction::Swipe {
                    x1,
                    y1,
                    x2,
                    y2,
                    duration_ms,
                    serial,
                } => {
                    let serial = resolve_serial(serial).await?;
                    println!("sending swipe ({x1},{y1}) → ({x2},{y2}) to {serial}...");
                    adb::shell(
                        &serial,
                        &format!("input swipe {x1} {y1} {x2} {y2} {duration_ms}"),
                    )
                    .await?;
                    println!("ok");
                }
                InputAction::Key { keycode, serial } => {
                    let serial = resolve_serial(serial).await?;
                    println!("sending key {keycode} to {serial}...");
                    adb::shell(&serial, &format!("input keyevent {keycode}")).await?;
                    println!("ok");
                }
                InputAction::Text { text, serial } => {
                    let serial = resolve_serial(serial).await?;
                    println!("sending text to {serial}...");
                    // Escape single quotes for Android input text command
                    let escaped = text.replace('\'', "\\'\\'");
                    adb::shell(&serial, &format!("input text '{escaped}'")).await?;
                    println!("ok");
                }
            }
        }
        Command::Screenshot { serial, output } => {
            let serial = resolve_serial(serial).await?;
            println!("capturing screenshot from {serial}...");
            let data = adb::screenshot(&serial).await?;
            let output_path = PathBuf::from(&output);
            std::fs::write(&output_path, &data)?;
            println!("saved to {}", output_path.display());
        }
        Command::Record {
            serial,
            output,
            dir,
            duration,
        } => {
            let serial = resolve_serial(serial).await?;
            let output_path = resolve_record_output(&serial, output, dir)?;
            println!(
                "recording {duration}s from {serial} to {}...",
                output_path.display()
            );
            record::record(&serial, 7100, &output_path, duration)?;
        }
        Command::Stream { serial, port } => {
            let serial = resolve_serial(serial).await?;
            println!("streaming from {serial} on port {port}...");
            stream::start(&serial, port)?;
        }
        Command::Sessions { since, format } => {
            let sessions = load_sessions(&since)?;
            if format == "json" {
                println!("{}", serde_json::to_string_pretty(&sessions)?);
            } else {
                if sessions.is_empty() {
                    println!("no sessions found");
                } else {
                    for s in &sessions {
                        println!("{} | {} | {}s", s.device_serial, s.started, s.duration_secs);
                    }
                }
            }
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
            devices
                .into_iter()
                .next()
                .map(|d| d.serial)
                .ok_or_else(|| anyhow::anyhow!("no devices connected"))
        }
    }
}

/// Resolve the Android server APK path.
/// Priority: OPENMIRROR_APK_PATH env var → bundled path relative to manifest.
fn resolve_apk_path() -> anyhow::Result<PathBuf> {
    if let Ok(path) = std::env::var("OPENMIRROR_APK_PATH") {
        let p = PathBuf::from(&path);
        if p.exists() {
            return Ok(p);
        }
        return Err(anyhow::anyhow!(
            "OPENMIRROR_APK_PATH set to '{path}' but file not found"
        ));
    }
    let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let apk = manifest_dir
        .join("../../android-server/server-apk/build/outputs/apk/debug/server-apk-debug.apk");
    if apk.exists() {
        return Ok(apk);
    }
    Err(anyhow::anyhow!(
        "APK not found at {}. Build: cd android-server && bash build-apk.sh, \
         or set OPENMIRROR_APK_PATH env var",
        apk.display()
    ))
}

fn resolve_record_output(
    serial: &str,
    output: Option<String>,
    dir: Option<String>,
) -> anyhow::Result<PathBuf> {
    if let Some(path) = output {
        return Ok(PathBuf::from(path));
    }

    let base_dir = if let Some(d) = dir {
        PathBuf::from(d)
    } else {
        dirs::video_dir()
            .unwrap_or_else(|| dirs::home_dir().unwrap_or_else(|| PathBuf::from(".")))
            .join("OpenMirror")
    };

    std::fs::create_dir_all(&base_dir)?;

    let timestamp = chrono::Local::now().format("%Y%m%d-%H%M%S");
    let filename = format!("openmirror-{}-{}.mp4", serial, timestamp);
    Ok(base_dir.join(filename))
}

#[derive(Serialize)]
struct Diagnostics {
    version: String,
    platform: String,
    devices: Vec<DeviceDiagnostics>,
}

#[derive(Serialize, Deserialize)]
struct Session {
    device_serial: String,
    started: String,
    duration_secs: u64,
}

fn load_sessions(since: &Option<String>) -> anyhow::Result<Vec<Session>> {
    let path = dirs::data_local_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join("openmirror")
        .join("sessions.json");

    if !path.exists() {
        return Ok(Vec::new());
    }

    let data = std::fs::read_to_string(&path)?;
    let mut sessions: Vec<Session> = serde_json::from_str(&data)?;

    if let Some(since_date) = since {
        sessions.retain(|s| s.started >= *since_date);
    }

    sessions.sort_by(|a, b| b.started.cmp(&a.started));
    Ok(sessions)
}

#[derive(Serialize)]
struct DeviceDiagnostics {
    serial: String,
    state: String,
}

async fn collect_diagnostics() -> anyhow::Result<Diagnostics> {
    let devices = adb::list_devices()
        .await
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
