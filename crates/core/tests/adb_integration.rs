// ponytail: requires OPENMIRROR_INTEGRATION_TEST=1 + ADB server + device/emulator
// run: OPENMIRROR_INTEGRATION_TEST=1 cargo test --test adb_integration -- --nocapture

use openmirror_core::protocol::frame::FramePayload;
use openmirror_core::transport::adb::{self, AdbDevice};

fn require_integration() {
    if std::env::var("OPENMIRROR_INTEGRATION_TEST").unwrap_or_default() != "1" {
        eprintln!("skip: set OPENMIRROR_INTEGRATION_TEST=1 to run");
        std::process::exit(0);
    }
}

fn first_device() -> AdbDevice {
    let rt = tokio::runtime::Runtime::new().unwrap();
    rt.block_on(async {
        let devices = adb::list_devices().await.expect("ADB server not running");
        assert!(!devices.is_empty(), "no devices connected");
        devices.into_iter().next().unwrap()
    })
}

#[test]
fn test_adb_list_devices() {
    require_integration();
    let rt = tokio::runtime::Runtime::new().unwrap();
    let devices = rt.block_on(adb::list_devices()).unwrap();
    assert!(!devices.is_empty());
    for d in &devices {
        assert!(!d.serial.is_empty());
        assert!(!d.state.is_empty());
    }
}

#[test]
fn test_adb_shell() {
    require_integration();
    let device = first_device();
    let rt = tokio::runtime::Runtime::new().unwrap();
    let out = rt
        .block_on(adb::shell(&device.serial, "echo hello"))
        .unwrap();
    assert!(out.contains("hello"));
}

#[test]
fn test_deploy_and_stream_100_frames() {
    require_integration();
    let device = first_device();
    let rt = tokio::runtime::Runtime::new().unwrap();

    rt.block_on(async {
        let candidates = [
            "android-server/server-apk/build/outputs/apk/debug/server-apk-debug.apk",
            "android-server/server-apk/build/outputs/apk/release/server-apk-release.apk",
        ];
        let apk = std::env::var("OPENMIRROR_APK_PATH")
            .ok()
            .or_else(|| {
                candidates
                    .iter()
                    .find(|path| std::path::Path::new(path).is_file())
                    .map(|path| path.to_string())
            })
            .unwrap_or_else(|| candidates[0].to_string());

        // deploy
        let result = adb::deploy_and_launch(&device.serial, &apk, 7100).await;
        if let Err(e) = &result {
            eprintln!("deploy failed (APK may need building first): {e}");
            eprintln!(
                "build: cd android-server && bash build-apk.sh debug (or set OPENMIRROR_APK_PATH)"
            );
            return;
        }

        // give app time to start
        tokio::time::sleep(tokio::time::Duration::from_secs(3)).await;

        // stream 100 frames, collect raw H.264 for ffprobe validation
        let mut stream = adb::RawAdbStream::connect(7100).await.expect("connect");
        let mut h264_stream = Vec::new();
        for i in 0..100 {
            let frame =
                tokio::time::timeout(tokio::time::Duration::from_secs(30), stream.read_frame())
                    .await
                    .expect("timeout")
                    .expect("read_frame");

            assert_eq!(frame.frame_type as u8, 0x02); // VideoFrame
            assert_eq!(frame.seq, i + 1);

            if let FramePayload::Video(vf) = &frame.payload {
                assert!(vf.width > 0);
                assert!(vf.height > 0);
                assert!(
                    !vf.data.data.is_empty(),
                    "empty frame data at seq {}",
                    frame.seq
                );
                h264_stream.extend_from_slice(&vf.data.data);
            } else {
                panic!("expected video frame, got {:?}", frame.frame_type);
            }
        }

        // Validate collected H.264 stream with ffprobe (skip if ffprobe not installed)
        eprintln!(
            "validating H.264 stream with ffprobe ({} bytes)...",
            h264_stream.len()
        );
        let ffprobe_result = tokio::process::Command::new("ffprobe")
            .args(["-v", "error", "-i", "pipe:0", "-f", "null", "-"])
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::piped())
            .spawn();

        match ffprobe_result {
            Ok(mut child) => {
                use tokio::io::AsyncWriteExt;
                if let Some(mut stdin) = child.stdin.take() {
                    stdin.write_all(&h264_stream).await.unwrap();
                    drop(stdin);
                }
                let output = child.wait_with_output().await.unwrap();
                if !output.status.success() {
                    let stderr = String::from_utf8_lossy(&output.stderr);
                    panic!("ffprobe validation failed:\n{stderr}");
                }
                eprintln!("ffprobe validation passed");
            }
            Err(_) => eprintln!("ffprobe not found, skipping stream validation"),
        }
    });
}
