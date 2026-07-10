#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use clap::Parser;

#[derive(Parser)]
#[command(name = "openmirror-desktop", version, about = "OpenMirror Desktop Application")]
struct Cli {
    /// Run in server mode (headless, gRPC API only)
    #[arg(long)]
    server: bool,
    
    /// Server port (only used with --server)
    #[arg(long, default_value = "50051")]
    port: u16,
}

fn main() {
    let cli = Cli::parse();
    
    if cli.server {
        // Server mode: run headless with gRPC API
        eprintln!("Starting OpenMirror in server mode on port {}", cli.port);
        // TODO: Start gRPC server
        eprintln!("gRPC server mode not yet implemented");
        std::process::exit(1);
    } else {
        openmirror_desktop::run();
    }
}
