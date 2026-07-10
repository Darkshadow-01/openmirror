#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use clap::Parser;

mod grpc;

#[derive(Parser)]
#[command(
    name = "openmirror-desktop",
    version,
    about = "OpenMirror Desktop Application"
)]
struct Cli {
    /// Run in server mode (headless, gRPC API only)
    #[arg(long)]
    server: bool,

    /// Server port (only used with --server)
    #[arg(long, default_value = "50051")]
    port: u16,
}

#[tokio::main]
async fn main() {
    let cli = Cli::parse();

    if cli.server {
        eprintln!("Starting OpenMirror gRPC server on 127.0.0.1:{}", cli.port);
        if let Err(e) = grpc::run_server(cli.port).await {
            eprintln!("gRPC server error: {e}");
            std::process::exit(1);
        }
    } else {
        openmirror_desktop::run();
    }
}
