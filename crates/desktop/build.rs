fn main() -> Result<(), Box<dyn std::error::Error>> {
    tauri_build::build();
    #[cfg(feature = "grpc")]
    tonic_build::compile_protos("proto/openmirror.proto")?;
    Ok(())
}
