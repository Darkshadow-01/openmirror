#[tokio::main]
async fn main() {
    if let Err(error) = openmirror_desktop::bridge::run().await {
        eprintln!("test-bridge failed: {error}");
        std::process::exit(1);
    }
}
